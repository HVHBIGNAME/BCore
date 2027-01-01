//! Placement, removal and the corresponding neighbor changes under one Level lock.
use bcore_core::BlockPos;

use super::state::{relative, ChestState};
use super::{
    block_entity_error, center, load_entity, local, loot_error, standard_chest, ChestEdit,
    ChestMember, ChestSlots, FeatureBlockEntity, GenerationError, LevelAccess, LootContext,
    MaterializedBlockEntity,
};
use crate::block_entity::PendingBlockEntity;
use crate::block_predicate::Direction;
use crate::generation::{LevelBlockChange, LevelBlockEdit};

pub(super) const UPDATE_ORDER: [Direction; 6] = [
    Direction::West,
    Direction::East,
    Direction::North,
    Direction::South,
    Direction::Down,
    Direction::Up,
];

struct Changes {
    blocks: Vec<LevelBlockChange>,
    water: Vec<BlockPos>,
}

impl LevelAccess<'_> {
    /// `prepare` runs before the first write. Return None to reject the whole
    /// operation (e.g. insufficient space for split stacks). It may not re-enter
    /// the world or publish a side effect. Only the removed half supplies slots.
    pub fn edit_chest<T>(
        &mut self,
        pos: BlockPos,
        expected: u32,
        action: ChestEdit,
        game_time: i64,
        prepare: impl FnOnce(&[LevelBlockChange], Option<&ChestSlots>) -> Option<T>,
    ) -> Result<Option<(LevelBlockEdit, T)>, GenerationError> {
        crate::generation::validate_generation_pos(pos.chunk())?;
        if self.block(pos) != Some(expected) {
            return Ok(None);
        }
        let Some(changes) = self.chest_changes(pos, expected, action)? else {
            return Ok(None);
        };
        let mut create = None;
        let mut detached = None;
        let prepared = match action {
            ChestEdit::Place(_) => {
                create = Some(empty_chest(
                    self.generator.version(),
                    pos,
                    changes.blocks[0].after,
                )?);
                prepare(&changes.blocks, None)
            }
            ChestEdit::Break => {
                let Some(mut member) = self.removed_chest(pos)? else {
                    return Ok(None);
                };
                let result = prepare(&changes.blocks, Some(member.inventory.slots()));
                if result.is_some()
                    && self
                        .state
                        .level(pos.chunk())?
                        .retained_proto
                        .shares_entity(local(pos))
                {
                    member.inventory.clear_after_removal();
                    detached = Some(member.prepare()?.entity);
                }
                result
            }
        };
        let Some(prepared) = prepared else {
            return Ok(None);
        };
        let mut edit = self.apply_changes(&changes.blocks)?;
        if let Some(entity) = create {
            self.state
                .region
                .owned_chunk_mut(pos.chunk())
                .feature_block_entities
                .insert(local(pos), entity);
        }
        if let Some(entity) = detached {
            self.state
                .level_mut(pos.chunk())
                .retained_proto
                .detach(local(pos), entity);
        }
        for p in changes.water {
            if self.state.schedule_water(p, game_time) {
                if let Err(i) = edit.changed_chunks.binary_search(&p.chunk()) {
                    edit.changed_chunks.insert(i, p.chunk());
                }
            }
        }
        Ok(Some((edit, prepared)))
    }

    fn removed_chest(&self, pos: BlockPos) -> Result<Option<ChestMember>, GenerationError> {
        let key = pos.chunk();
        let engine = self.chest_catalog(key)?;
        let Some(mut member) = ChestMember::load(&self.state, key, local(pos), engine, false)?
        else {
            return Ok(None);
        };
        let world = self.loot_world();
        if !standard_chest(&member.entity) || !member.can_unpack(engine, &world, false) {
            return Ok(None);
        }
        // Preview only on the detached member, with its explicit seed. A failed
        // reservation leaves the canonical pending tag and all live RNGs intact.
        member
            .inventory
            .unpack_with_context(
                engine,
                LootContext::CHEST.with_location(Some(center(member.origin)), &world),
            )
            .map_err(|e| loot_error(key, e))?;
        Ok(Some(member))
    }

    fn chest_changes(
        &self,
        pos: BlockPos,
        before: u32,
        action: ChestEdit,
    ) -> Result<Option<Changes>, GenerationError> {
        let (after, required) = match action {
            ChestEdit::Place(request) => {
                let Some(state) = request.resolve(before, |dir| self.block(relative(pos, dir)?))
                else {
                    return Ok(None);
                };
                (state.id(), state.partner)
            }
            ChestEdit::Break => {
                let Some(state) = ChestState::read(before) else {
                    return Ok(None);
                };
                (state.replacement(), state.partner)
            }
        };
        let mut blocks = vec![LevelBlockChange { pos, before, after }];
        let mut water = Vec::new();
        let placed = ChestState::read(after);
        for dir in UPDATE_ORDER {
            let p = relative(pos, dir).expect("validated level position");
            let Some(id) = self.block(p) else {
                if Some(dir) == required {
                    return Ok(None);
                }
                continue;
            };
            let Some(neighbor) = ChestState::read(id) else {
                continue;
            };
            if neighbor.wet {
                water.push(p);
            }
            let updated = neighbor.updated(dir.opposite(), placed);
            if neighbor == updated {
                continue;
            }
            let next = updated.id();
            let chunk = self
                .state
                .region
                .owned_chunk_ref(p.chunk())
                .expect("loaded neighbor");
            let Some((entity, _, origin, _)) =
                load_entity(&chunk, local(p), false, self.generator.version())
                    .map_err(|e| block_entity_error(p.chunk(), "chest connection", e))?
            else {
                return Ok(None);
            };
            if !entity.valid_for(next, origin) {
                return Ok(None);
            }
            blocks.push(LevelBlockChange {
                pos: p,
                before: id,
                after: next,
            });
        }
        // Updating a partner notifies the new half in turn.
        if placed.is_some_and(|s| s.wet && s.partner.is_some()) {
            water.push(pos);
        }
        Ok(Some(Changes { blocks, water }))
    }
}

fn empty_chest(
    version: crate::WorldgenVersion,
    pos: BlockPos,
    state: u32,
) -> Result<FeatureBlockEntity, GenerationError> {
    let xyz = (pos.x, pos.y, pos.z);
    let entity = PendingBlockEntity::dummy(xyz)
        .materialize_for(version, state, xyz)
        .map_err(|e| block_entity_error(pos.chunk(), "chest placement", e))?;
    match entity {
        MaterializedBlockEntity::Feature(chest) => Ok(chest),
        _ => Err(GenerationError::BlockEditFailed {
            pos,
            detail: "invalid chest factory".into(),
        }),
    }
}
