//! Compare-and-write on canonical Level data without generation.
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard, TryLockError};

use bcore_core::{BlockPos, ChunkPos};

use super::full::ChunkLifecycle;
use super::{GenerationError, GenerationState, GenerationWorld};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelBlockChange {
    pub pos: BlockPos,
    pub before: u32,
    pub after: u32,
}

#[derive(Debug, Clone)]
pub struct LevelBlockEdit {
    pub pos: BlockPos,
    pub before: u32,
    pub after: u32,
    pub neighbors: Vec<LevelBlockChange>,
    pub changed_chunks: Vec<ChunkPos>,
    pub light_changed_chunks: Vec<ChunkPos>,
}

/// One loaded-world batch, acquired between generation stages. Methods never
/// request generation or re-enter the generation mutex.
pub struct LevelAccess<'a> {
    pub(super) state: MutexGuard<'a, GenerationState>,
    pub(super) generator: crate::WorldGenerator,
}

impl GenerationWorld {
    pub fn level_access(&self) -> Result<LevelAccess<'_>, GenerationError> {
        Ok(LevelAccess {
            state: self.state.lock().map_err(|_| GenerationError::Poisoned)?,
            generator: self.generator,
        })
    }

    pub fn try_level_access(&self) -> Result<Option<LevelAccess<'_>>, GenerationError> {
        match self.state.try_lock() {
            Ok(state) => {
                self.runtime_waiting.store(false, Ordering::Release);
                self.runtime_wake.notify_one();
                Ok(Some(LevelAccess {
                    state,
                    generator: self.generator,
                }))
            }
            Err(TryLockError::WouldBlock) => {
                self.runtime_waiting.store(true, Ordering::Release);
                Ok(None)
            }
            Err(TryLockError::Poisoned(_)) => Err(GenerationError::Poisoned),
        }
    }

    /// Mutate an existing Level object. The protocol owner validates the player,
    /// thread, mode, reach and supported block set before entering this boundary.
    pub fn edit_level_block(
        &self,
        pos: BlockPos,
        expected: u32,
        after: u32,
    ) -> Result<Option<LevelBlockEdit>, GenerationError> {
        self.level_access()?.edit_block(pos, expected, after)
    }
}

impl LevelAccess<'_> {
    /// Pin the block data of an existing Level for reads outside the generation
    /// mutex. Later writes use the region's existing copy-on-write boundary.
    pub fn shared_chunk(&self, pos: ChunkPos) -> Option<Arc<crate::GeneratedChunk>> {
        self.state.level(pos).ok()?;
        self.state.region.owned_chunk(pos)
    }

    pub fn block(&self, pos: BlockPos) -> Option<u32> {
        if self.state.level(pos.chunk()).is_err() {
            return None;
        }
        let (x, y, z) = pos.local();
        self.state
            .region
            .owned_chunk_ref(pos.chunk())?
            .get(x as usize, y, z as usize)
    }

    pub fn snapshot(&self, pos: ChunkPos) -> Result<crate::GeneratedChunk, GenerationError> {
        self.state.level(pos)?;
        Ok(self
            .state
            .region
            .owned_chunk_ref(pos)
            .expect("Level storage")
            .clone())
    }

    pub fn read_light<R>(
        &self,
        pos: ChunkPos,
        read: impl FnOnce(&crate::lighting::ChunkLight) -> R,
    ) -> Option<R> {
        self.state.level(pos).ok()?;
        let chunk = self.state.region.owned_chunk_ref(pos)?;
        chunk.light().map(read)
    }

    pub fn edit_block(
        &mut self,
        pos: BlockPos,
        expected: u32,
        after: u32,
    ) -> Result<Option<LevelBlockEdit>, GenerationError> {
        super::validate_generation_pos(pos.chunk())?;
        let error = |detail: String| GenerationError::BlockEditFailed { pos, detail };
        let editable = |state: u32| {
            (state as usize) < bcore_registry::BLOCK_STATE_COUNT
                || (self.generator.version() == crate::WorldgenVersion::V26_3
                    && crate::block_predicate::catalog()
                        .block(state)
                        .is_ok_and(|(key, _)| {
                            matches!(
                                key,
                                "minecraft:poplar_planks"
                                    | "minecraft:poplar_log"
                                    | "minecraft:poplar_wood"
                                    | "minecraft:stripped_poplar_log"
                                    | "minecraft:stripped_poplar_wood"
                            )
                        }))
        };
        if !(crate::MIN_Y..=crate::MAX_Y).contains(&pos.y) || !editable(after) {
            return Err(error("block position or registry ID".into()));
        }
        let before = self
            .block(pos)
            .ok_or(GenerationError::NotConverted(pos.chunk()))?;
        if before != expected || before == after {
            return Ok(None);
        }
        // The legacy entity flags cannot classify arbitrary extension states.
        if !editable(before)
            || crate::block_entity::has_block_entity(before)
            || crate::block_entity::has_block_entity(after)
        {
            return Err(error(
                "block entity replacement requires its ownership boundary".into(),
            ));
        }
        self.apply_changes(&[LevelBlockChange { pos, before, after }])
            .map(Some)
    }

    /// The caller has already prepared all block-entity ownership changes.
    /// Check the whole batch before publishing any block or updated heightmap.
    pub(super) fn apply_changes(
        &mut self,
        writes: &[LevelBlockChange],
    ) -> Result<LevelBlockEdit, GenerationError> {
        let (&first, neighbors) = writes.split_first().expect("nonempty level edit");
        let error = |detail: String| GenerationError::BlockEditFailed {
            pos: first.pos,
            detail,
        };
        if let Some(reason) = &self.state.light_missing {
            return Err(error(format!("shared lighting unavailable: {reason}")));
        }
        let mut changed = BTreeSet::new();
        let mut light_inputs = Vec::with_capacity(writes.len());
        for &LevelBlockChange { pos, before, after } in writes {
            if self.block(pos) != Some(before) {
                return Err(error(format!("stale block at {pos:?}")));
            }
            let coords = (pos.x, pos.y, pos.z);
            if self
                .state
                .light
                .registered_block(coords)
                .is_some_and(|s| s != before)
            {
                return Err(error("canonical block and light input disagree".into()));
            }
            changed.insert(pos.chunk());
            light_inputs.push((coords, after));
        }
        let state = &mut *self.state;
        for &key in &changed {
            let pos = key.block_start();
            if state
                .light
                .registered_block((pos.x, pos.y, pos.z))
                .is_none()
            {
                let chunk = state.region.owned_chunk_ref(key).expect("Level storage");
                state
                    .light
                    .register_chunk(key, chunk.states())
                    .map_err(|e| error(e.to_string()))?;
            }
        }
        state
            .light
            .apply_block_updates(&light_inputs)
            .map_err(|e| error(e.to_string()))?;
        for &LevelBlockChange { pos, after, .. } in writes {
            let (x, y, z) = pos.local();
            assert!(state
                .region
                .owned_chunk_mut(pos.chunk())
                .set(x as usize, y, z as usize, after));
        }
        let light_changed = state.collect_light_changes(&mut changed);
        Ok(LevelBlockEdit {
            pos: first.pos,
            before: first.before,
            after: first.after,
            neighbors: neighbors.to_vec(),
            changed_chunks: changed.into_iter().collect(),
            light_changed_chunks: light_changed,
        })
    }
}

impl GenerationState {
    fn collect_light_changes(&mut self, changed: &mut BTreeSet<ChunkPos>) -> Vec<ChunkPos> {
        let mut light_changed = Vec::new();
        for column in self.light.take_changed_columns() {
            if self.region.owned_chunk(column).is_none() {
                continue;
            }
            let light = self.light.chunk_light(column);
            let light = if self.light.is_initialized(column)
                || light
                    .sections
                    .iter()
                    .any(|section| section.sky.is_some() || section.block.is_some())
            {
                Some(light)
            } else {
                None
            };
            let differs = self
                .region
                .owned_chunk_ref(column)
                .expect("retained light column")
                .light()
                != light.as_ref();
            if !differs {
                continue;
            }
            self.region.owned_chunk_mut(column).light = light;
            if self
                .holders
                .get(&(column.x, column.z))
                .is_some_and(|holder| matches!(holder.lifecycle, ChunkLifecycle::Level(_)))
            {
                changed.insert(column);
                light_changed.push(column);
            }
        }
        light_changed
    }
}
