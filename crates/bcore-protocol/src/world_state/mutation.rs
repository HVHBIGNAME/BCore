//! World-scoped block ownership, payload invalidation and inert BCC dirty saves.
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, RwLockReadGuard, RwLockWriteGuard, TryLockError};
use std::thread::{self, ThreadId};

use bcore_core::{BlockPos, ChunkPos};
use bcore_worldgen::block_entity::{ChestInventory, ChestSlots};
use bcore_worldgen::generation::{
    ChestEdit, ChestLayout, LevelAccess, LevelBlockChange, LevelBlockEdit,
};
#[cfg(test)]
use bcore_worldgen::generation::{ChunkAccessKind, ChunkStatus};
use bcore_worldgen::loot::ItemStack;

use super::{payload_shard, Ordering, World, WorldError};

type PublishedLevels = HashMap<ChunkPos, Arc<bcore_worldgen::GeneratedChunk>>;

/// A read-only view of already published Level blocks. Only the gameplay thread
/// consumes this view. It must be released before making a block edit.
pub(crate) struct PublishedBlocks<'a> {
    levels: RwLockReadGuard<'a, PublishedLevels>,
    version: crate::chunk_store::ChunkStoreVersion,
}

impl PublishedBlocks<'_> {
    pub(crate) fn version(&self) -> crate::chunk_store::ChunkStoreVersion {
        self.version
    }

    pub(crate) fn has_column(&self, pos: ChunkPos) -> bool {
        self.levels.contains_key(&pos)
    }

    pub(crate) fn loaded_block(&self, pos: BlockPos) -> Option<u32> {
        let (x, y, z) = pos.local();
        self.levels
            .get(&pos.chunk())?
            .get(x as usize, y, z as usize)
    }
}

#[derive(Debug)]
pub(crate) struct WorldMutationOwner {
    world: World,
    thread: ThreadId,
    _local: PhantomData<Rc<()>>,
}

pub(crate) struct WorldUpdates<'a> {
    pub(super) world: &'a World,
    pub(super) access: LevelAccess<'a>,
    _publication: RwLockWriteGuard<'a, ()>,
}

impl WorldUpdates<'_> {
    pub(crate) fn loaded_block(&self, pos: BlockPos) -> Option<u32> {
        self.access.block(pos)
    }

    pub(crate) fn chest_layout(
        &self,
        pos: BlockPos,
        blocked: impl Fn(BlockPos) -> bool,
    ) -> Option<ChestLayout> {
        self.access.chest_layout(pos, blocked)
    }

    fn with_unpinned_levels<R, const N: usize>(
        &mut self,
        keys: [ChunkPos; N],
        edit: impl FnOnce(&mut LevelAccess<'_>, &mut PublishedLevels) -> R,
    ) -> R {
        // Repeated keys (both halves in one column) release only one pin.
        // Restore the current snapshots together even on a rejected comparison.
        let mut levels = self.world.inner.levels.write().expect("published levels");
        let published = keys.map(|key| levels.remove(&key).is_some());
        let result = edit(&mut self.access, &mut levels);
        for (key, pinned) in keys.into_iter().zip(published) {
            if pinned {
                let current = self
                    .access
                    .shared_chunk(key)
                    .expect("retained published level");
                levels.insert(key, current);
            }
        }
        result
    }

    fn with_chest<R>(
        &mut self,
        layout: ChestLayout,
        edit: impl FnOnce(&mut LevelAccess<'_>, &mut dyn FnMut(&[ChunkPos])) -> R,
    ) -> R {
        let first = layout.first().chunk();
        let second = layout.second().map_or(first, BlockPos::chunk);
        let world = self.world;
        self.with_unpinned_levels([first, second], |access, _| {
            edit(access, &mut |keys| world.record_edit(keys))
        })
    }

    pub(crate) fn open_chest(
        &mut self,
        layout: ChestLayout,
        spectator: bool,
        admitted: impl Fn(&ItemStack) -> bool,
    ) -> Result<Option<Arc<[Option<ItemStack>]>>, WorldError> {
        let result = self.with_chest(layout, |access, changed| {
            access.open_chest_menu(layout, spectator, admitted, changed)
        })?;
        Ok(result.map(|members| {
            members
                .into_iter()
                .flat_map(ChestInventory::into_slots)
                .collect()
        }))
    }

    pub(crate) fn replace_chest_slots(
        &mut self,
        layout: ChestLayout,
        before: &[Option<ItemStack>],
        slots: &[Option<ItemStack>],
    ) -> Result<bool, WorldError> {
        Ok(self.with_chest(layout, |access, changed| {
            access.replace_chest_menu(layout, before, slots, changed)
        })?)
    }

    pub(crate) fn edit_chest<T>(
        &mut self,
        pos: BlockPos,
        expected: u32,
        edit: ChestEdit,
        now: i64,
        prepare: impl FnOnce(&[LevelBlockChange], Option<&ChestSlots>) -> Option<T>,
    ) -> Result<Option<(LevelBlockEdit, T)>, WorldError> {
        let keys = [
            pos,
            pos + BlockPos::new(-1, 0, 0),
            pos + BlockPos::new(1, 0, 0),
            pos + BlockPos::new(0, 0, -1),
            pos + BlockPos::new(0, 0, 1),
        ]
        .map(BlockPos::chunk);
        self.edit_blocks(keys, |access| {
            access.edit_chest(pos, expected, edit, now, prepare)
        })
    }

    pub(crate) fn edit_block(
        &mut self,
        pos: BlockPos,
        expected: u32,
        after: u32,
    ) -> Result<Option<LevelBlockEdit>, WorldError> {
        let result = self.edit_blocks([pos.chunk()], |access| {
            Ok(access
                .edit_block(pos, expected, after)?
                .map(|edit| (edit, ())))
        })?;
        Ok(result.map(|(edit, ())| edit))
    }

    fn edit_blocks<T, const N: usize>(
        &mut self,
        keys: [ChunkPos; N],
        apply: impl FnOnce(
            &mut LevelAccess<'_>,
        )
            -> Result<Option<(LevelBlockEdit, T)>, bcore_worldgen::GenerationError>,
    ) -> Result<Option<(LevelBlockEdit, T)>, WorldError> {
        let world = self.world;
        self.with_unpinned_levels(keys, |access, levels| {
            let Some((edit, prepared)) = apply(access)? else {
                return Ok(None);
            };
            // Relighting can detach additional columns. Refresh those still
            // pinned before releasing the same lock as the edited blocks.
            for key in &edit.light_changed_chunks {
                if let Some(snapshot) = levels.get_mut(key) {
                    *snapshot = access.shared_chunk(*key).expect("retained neighbour");
                }
            }
            world.record_edit(&edit.changed_chunks);
            Ok(Some((edit, prepared)))
        })
    }

    pub(crate) fn light_payload(&self, pos: ChunkPos) -> Option<Vec<u8>> {
        self.access
            .read_light(pos, crate::chunk::encode_native_light_payload)
    }
}

impl Drop for WorldMutationOwner {
    fn drop(&mut self) {
        let mut owner = self
            .world
            .inner
            .mutation_owner
            .lock()
            .expect("world mutation owner lock");
        if *owner == Some(self.thread) {
            *owner = None;
        }
    }
}

impl World {
    pub(crate) fn blocks(&self) -> PublishedBlocks<'_> {
        PublishedBlocks {
            levels: self.inner.levels.read().expect("published levels"),
            version: self.version(),
        }
    }

    pub(crate) fn has_dirty_chunks(&self) -> bool {
        !self
            .inner
            .dirty_chunks
            .lock()
            .expect("dirty chunk lock")
            .is_empty()
    }

    pub(crate) fn bind_mutations(&self) -> Result<WorldMutationOwner, WorldError> {
        let mut owner = self
            .inner
            .mutation_owner
            .lock()
            .expect("world mutation owner lock");
        if owner.is_some() {
            return Err(WorldError::Mutation("world already has a mutation owner"));
        }
        let thread = thread::current().id();
        *owner = Some(thread);
        Ok(WorldMutationOwner {
            world: self.clone(),
            thread,
            _local: PhantomData,
        })
    }

    pub(super) fn check_mutation_owner(
        &self,
        owner: &WorldMutationOwner,
    ) -> Result<(), WorldError> {
        if !Arc::ptr_eq(&self.inner, &owner.world.inner) || thread::current().id() != owner.thread {
            return Err(WorldError::Mutation(
                "foreign world or wrong mutation thread",
            ));
        }
        Ok(())
    }

    pub(crate) fn read_publication(&self) -> RwLockReadGuard<'_, ()> {
        self.inner
            .publication
            .read()
            .expect("world publication lock")
    }

    pub(crate) fn try_updates(
        &self,
        owner: &WorldMutationOwner,
    ) -> Result<Option<WorldUpdates<'_>>, WorldError> {
        self.check_mutation_owner(owner)?;
        let publication = match self.inner.publication.try_write() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(_)) => {
                return Err(WorldError::Mutation("world publication lock poisoned"))
            }
        };
        let Some(access) = self.inner.generation.try_level_access()? else {
            return Ok(None);
        };
        Ok(Some(WorldUpdates {
            world: self,
            access,
            _publication: publication,
        }))
    }

    #[cfg(test)]
    pub(crate) fn loaded_block(&self, pos: BlockPos) -> Result<Option<u32>, WorldError> {
        if !(crate::chunk::MIN_Y..=crate::chunk::MAX_Y).contains(&pos.y) {
            return Ok(None);
        }
        let Some(access) = self
            .inner
            .generation
            .chunk_access(pos.chunk(), ChunkStatus::Full)?
        else {
            return Ok(None);
        };
        Ok(access.read(|view| {
            if view.kind != ChunkAccessKind::Level {
                return None;
            }
            let (x, y, z) = pos.local();
            view.chunk.get(x as usize, y, z as usize)
        })?)
    }

    #[cfg(test)]
    pub(crate) fn edit_loaded_block(
        &self,
        owner: &WorldMutationOwner,
        pos: BlockPos,
        expected: u32,
        state: u32,
    ) -> Result<Option<LevelBlockEdit>, WorldError> {
        self.check_mutation_owner(owner)?;
        let publication = self
            .inner
            .publication
            .write()
            .expect("world publication lock");
        let mut updates = WorldUpdates {
            world: self,
            access: self.inner.generation.level_access()?,
            _publication: publication,
        };
        updates.edit_block(pos, expected, state)
    }

    fn record_edit(&self, changed_chunks: &[ChunkPos]) {
        let revision = self.inner.mutation_revision.fetch_add(1, Ordering::Relaxed);
        assert_ne!(revision, u64::MAX, "world mutation revision exhausted");
        let mut dirty = self.inner.dirty_chunks.lock().expect("dirty chunk lock");
        for pos in changed_chunks {
            self.inner.payloads[payload_shard(pos.x, pos.z)]
                .write()
                .expect("payload shard lock")
                .remove(&(pos.x, pos.z));
            dirty.insert(*pos, revision);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor, Write};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;

    use super::*;
    use crate::chunk::{block_state, ChunkColumn};
    use crate::chunk_store::{encode_chunk, ChunkStore};
    use crate::shared::ServerState;
    use crate::world::PlayerView;

    fn column() -> ChunkColumn {
        let mut column = ChunkColumn::flat();
        assert!(column.set(0, 64, 0, block_state::STONE));
        assert!(column.set(3, 70, 3, block_state::CHEST));
        assert!(column.set_pending_block_entity(
            ChunkPos::new(0, 0),
            3,
            70,
            3,
            bcore_worldgen::block_entity::PendingBlockEntity::dummy((3, 70, 3))
        ));
        column
    }

    fn world() -> (World, ChunkColumn) {
        let world = World::in_memory(0);
        let column = column();
        world
            .inner
            .generation
            .admit_saved_chunks(vec![column.clone().into_saved_data(ChunkPos::new(0, 0))])
            .unwrap();
        (world, column)
    }

    #[test]
    fn chest_promotion_and_slot_writes_replace_the_pin_and_survive_older_save_completions() {
        use bcore_worldgen::loot::LootEngine;
        let (world, _) = world();
        let pos = BlockPos::new(3, 70, 3);
        let layout = ChestLayout::single(pos);
        let key = pos.chunk();
        let owner = world.bind_mutations().unwrap();
        world.try_chunk_payload(0, 0).unwrap();
        let snapshot = {
            let mut batch = world.try_updates(&owner).unwrap().unwrap();
            let chest = batch.open_chest(layout, false, |_| true).unwrap().unwrap();
            assert!(chest.iter().all(Option::is_none));
            assert!(world.cached_chunk(0, 0).is_none());
            assert!(world.has_dirty_chunks());
            assert!(world.blocks().levels[&key]
                .pending_block_entities()
                .is_empty());
            batch.dirty_snapshot().unwrap()
        };
        world.try_chunk_payload(0, 0).unwrap();
        let mut batch = world.try_updates(&owner).unwrap().unwrap();
        let before = batch.open_chest(layout, false, |_| true).unwrap().unwrap();
        assert!(world.cached_chunk(0, 0).is_some());
        let mut slots = before.to_vec();
        slots[5] = Some(
            LootEngine::vanilla()
                .unwrap()
                .item_stack("minecraft:egg", 16)
                .unwrap(),
        );
        assert!(batch.replace_chest_slots(layout, &before, &slots).unwrap());
        assert!(world.cached_chunk(0, 0).is_none());
        assert!(Arc::ptr_eq(
            &world.blocks().levels[&key],
            &batch.access.shared_chunk(key).unwrap()
        ));
        world.complete_dirty_save(&owner, &snapshot).unwrap();
        assert!(world.has_dirty_chunks());
        world
            .complete_dirty_save(&owner, &batch.dirty_snapshot().unwrap())
            .unwrap();
        assert!(!batch.replace_chest_slots(layout, &before, &slots).unwrap());
        assert_eq!(
            batch
                .open_chest(layout, false, |_| true)
                .unwrap()
                .unwrap()
                .as_ref(),
            slots
        );
        assert!(!world.has_dirty_chunks());
    }

    #[test]
    fn paired_chest_writes_publish_one_revision_and_refresh_only_changed_columns() {
        use bcore_worldgen::block_entity::PendingBlockEntity;
        use bcore_worldgen::loot::LootEngine;
        use bcore_worldgen::structure::template_pool::StructureAssets;

        let world = World::in_memory(0);
        let positions = [BlockPos::new(16, 70, 8), BlockPos::new(15, 70, 8)];
        let keys = positions.map(BlockPos::chunk);
        let mut columns = Vec::new();
        let registry = &StructureAssets::bundled().blocks;
        for (pos, side) in positions.into_iter().zip(["right", "left"]) {
            let mut column = ChunkColumn::flat();
            let x = pos.local().0 as usize;
            assert!(column.set(
                x,
                70,
                8,
                registry
                    .with_property(block_state::CHEST, "type", side)
                    .unwrap()
            ));
            assert!(column.set_pending_block_entity(
                pos.chunk(),
                x,
                70,
                8,
                PendingBlockEntity::dummy((pos.x, 70, 8))
            ));
            columns.push(column.into_saved_data(pos.chunk()));
        }
        world.inner.generation.admit_saved_chunks(columns).unwrap();
        let owner = world.bind_mutations().unwrap();
        let cache = || {
            for key in keys {
                world.try_chunk_payload(key.x, key.z).unwrap();
            }
        };
        let check_pins = |batch: &WorldUpdates<'_>| {
            for key in keys {
                assert!(Arc::ptr_eq(
                    &world.blocks().levels[&key],
                    &batch.access.shared_chunk(key).unwrap()
                ));
            }
        };
        cache();
        let mut batch = world.try_updates(&owner).unwrap().unwrap();
        let layout = batch.chest_layout(positions[1], |_| false).unwrap();
        let before = batch.open_chest(layout, false, |_| true).unwrap().unwrap();
        assert_eq!(before.len(), 54);
        let first = batch.dirty_snapshot().unwrap();
        let mut next = before.to_vec();
        let engine = LootEngine::vanilla().unwrap();
        for i in [0, 53] {
            next[i] = Some(engine.item_stack("minecraft:egg", 8).unwrap());
        }
        assert!(batch.replace_chest_slots(layout, &before, &next).unwrap());
        check_pins(&batch);
        let second = batch.dirty_snapshot().unwrap();
        world.complete_dirty_save(&owner, &first).unwrap();
        {
            let dirty = world.inner.dirty_chunks.lock().unwrap();
            assert_eq!(dirty.len(), 2);
            assert_eq!(dirty[&keys[0]], dirty[&keys[1]]);
        }
        drop(batch);
        cache();
        let mut batch = world.try_updates(&owner).unwrap().unwrap();
        let mut last = next.clone();
        last[53] = None;
        assert!(!batch.replace_chest_slots(layout, &before, &last).unwrap());
        check_pins(&batch);
        assert_eq!(world.cached_payloads(), 2);
        assert!(batch.replace_chest_slots(layout, &next, &last).unwrap());
        check_pins(&batch);
        world.complete_dirty_save(&owner, &second).unwrap();
        assert_eq!(world.cached_payloads(), 1);
        assert!(world.cached_chunk(keys[0].x, keys[0].z).is_some());
        assert_eq!(
            world
                .inner
                .dirty_chunks
                .lock()
                .unwrap()
                .keys()
                .copied()
                .collect::<Vec<_>>(),
            [keys[1]]
        );
        world
            .complete_dirty_save(&owner, &batch.dirty_snapshot().unwrap())
            .unwrap();
        assert!(!world.has_dirty_chunks());
    }

    #[test]
    fn chest_join_and_split_publish_one_revision_including_distant_light_changes() {
        use bcore_worldgen::block_entity::{ChestKind, PendingBlockEntity};
        use bcore_worldgen::block_predicate::Direction;
        use bcore_worldgen::generation::ChestPlacement;
        use bcore_worldgen::lighting::GenerationLight;

        let world = World::in_memory_version(42, crate::chunk_store::ChunkStoreVersion::V26_3);
        let left = BlockPos::new(15, 65, 10);
        let right = BlockPos::new(16, 65, 10);
        let keys = [
            left.chunk(),
            right.chunk(),
            ChunkPos::new(0, 1),
            ChunkPos::new(1, 1),
        ];
        let mut light = GenerationLight::default();
        let columns = keys.map(|key| {
            let mut col = ChunkColumn::flat();
            if key == left.chunk() {
                assert!(col.set(15, 65, 10, block_state::CHEST));
                assert!(col.set_pending_block_entity(
                    key,
                    15,
                    65,
                    10,
                    PendingBlockEntity::dummy((15, 65, 10))
                ));
            } else if key == right.chunk() {
                assert!(col.set(0, 65, 10, block_state::LAVA));
            }
            light.initialize_chunk(key, col.states()).unwrap();
            (key, col)
        });
        for key in keys {
            light.propagate_chunk(key).unwrap();
        }
        let saved = columns
            .into_iter()
            .map(|(key, mut col)| {
                assert!(col.set_light(light.chunk_light(key)));
                col.into_saved_data_with_worldgen(key, true)
            })
            .collect();
        world.inner.generation.admit_saved_chunks(saved).unwrap();
        let owner = world.bind_mutations().unwrap();
        let cache = || keys.map(|key| world.try_chunk_payload(key.x, key.z).unwrap());
        let pins = || keys.map(|key| world.blocks().levels[&key].clone());
        let original = cache();
        let old = pins();
        let request = ChestEdit::Place(ChestPlacement {
            kind: ChestKind::Normal,
            yaw: 0.,
            face: Direction::Up,
            secondary: false,
        });
        let mut batch = world.try_updates(&owner).unwrap().unwrap();
        assert!(batch
            .edit_chest(right, block_state::AIR, request, 0, |_, _| -> Option<()> {
                panic!("stale state")
            })
            .unwrap()
            .is_none());
        assert!(batch
            .edit_chest(right, block_state::LAVA, request, 0, |changes, slots| {
                assert_eq!(changes.len(), 2);
                assert!(slots.is_none());
                None::<()>
            })
            .unwrap()
            .is_none());
        assert!(batch
            .edit_block(left, block_state::CHEST, block_state::AIR)
            .is_err());
        assert!(!world.has_dirty_chunks());
        assert_eq!(world.cached_payloads(), 4);
        assert!(pins().iter().zip(&old).all(|(a, b)| Arc::ptr_eq(a, b)));
        let (edit, ()) = batch
            .edit_chest(right, block_state::LAVA, request, 1, |_, _| Some(()))
            .unwrap()
            .unwrap();
        assert_eq!(edit.neighbors[0].pos, left);
        assert!(edit.light_changed_chunks.contains(&keys[3]));
        let check = |batch: &WorldUpdates<'_>, edit: &LevelBlockEdit| {
            let dirty = world.inner.dirty_chunks.lock().unwrap();
            assert_eq!(
                dirty.keys().copied().collect::<Vec<_>>(),
                edit.changed_chunks
            );
            for key in keys {
                assert!(Arc::ptr_eq(
                    &world.blocks().levels[&key],
                    &batch.access.shared_chunk(key).unwrap()
                ));
                assert_eq!(
                    world.cached_chunk(key.x, key.z).is_none(),
                    dirty.contains_key(&key)
                );
            }
            assert!(dirty.values().all(|&r| r == dirty[&right.chunk()]));
            dirty[&right.chunk()]
        };
        let joined = check(&batch, &edit);
        assert_eq!(
            world.blocks().loaded_block(left),
            Some(edit.neighbors[0].after)
        );
        assert_eq!(world.blocks().loaded_block(right), Some(edit.after));
        assert_eq!(old[1].get(0, 65, 10), Some(block_state::LAVA));
        assert_ne!(old[3].light(), pins()[3].light());
        let first = batch.dirty_snapshot().unwrap();
        drop(batch);
        let paired = cache();
        for i in [0, 1, 3] {
            assert_ne!(original[i], paired[i]);
        }
        let mut batch = world.try_updates(&owner).unwrap().unwrap();
        let (split, slots) = batch
            .edit_chest(right, edit.after, ChestEdit::Break, 2, |_, slots| {
                slots.cloned()
            })
            .unwrap()
            .unwrap();
        assert!(slots.iter().all(Option::is_none));
        world.complete_dirty_save(&owner, &first).unwrap();
        assert_eq!(check(&batch, &split), joined + 1);
        assert_eq!(world.blocks().loaded_block(left), Some(block_state::CHEST));
        assert_eq!(world.blocks().loaded_block(right), Some(block_state::AIR));
        assert_eq!(
            old[0].pending_block_entities(),
            pins()[0].pending_block_entities()
        );
    }

    #[test]
    fn physics_reads_survive_eviction_and_busy_generation_and_follow_canonical_edits() {
        let (world, _) = world();
        let pos = BlockPos::new(0, 64, 0);
        let owner = world.bind_mutations().unwrap();
        assert_eq!(world.blocks().loaded_block(pos), None);
        world.try_chunk_payload(0, 0).unwrap();
        world.clear_cache();
        {
            let _generation = world.inner.generation.level_access().unwrap();
            let view = world.blocks();
            assert_eq!(view.loaded_block(pos), Some(block_state::STONE));
            assert_eq!(view.loaded_block(BlockPos::new(16, 64, 0)), None);
        }
        assert!(world
            .edit_loaded_block(&owner, pos, block_state::AIR, block_state::DIRT)
            .unwrap()
            .is_none());
        assert_eq!(world.blocks().loaded_block(pos), Some(block_state::STONE));
        world
            .edit_loaded_block(&owner, pos, block_state::STONE, block_state::AIR)
            .unwrap()
            .unwrap();
        assert_eq!(world.blocks().loaded_block(pos), Some(block_state::AIR));
        assert_eq!(world.loaded_block(pos).unwrap(), Some(block_state::AIR));
        assert!(world.generation_progress(1, 0).unwrap().is_none());
    }

    #[test]
    fn clean_tick_never_waits_for_a_chunk_publication_reader() {
        let world = World::in_memory(0);
        let publication = world.read_publication();
        let running = world.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let owner = running.bind_mutations().unwrap();
            tx.send(running.flush_dirty_chunks(&owner).unwrap())
                .unwrap();
        });
        let completed = rx.recv_timeout(std::time::Duration::from_secs(1));
        drop(publication);
        worker.join().unwrap();
        assert_eq!(
            completed.unwrap(),
            0,
            "clean tick must not acquire publication lock"
        );
    }

    #[test]
    fn busy_generation_defers_updates_instead_of_waiting_on_the_tick_thread() {
        let world = World::in_memory(0);
        let busy = world.inner.generation.level_access().unwrap();
        let running = world.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let owner = running.bind_mutations().unwrap();
            tx.send(running.try_updates(&owner).unwrap().is_none())
                .unwrap();
        });
        let deferred = rx.recv_timeout(std::time::Duration::from_secs(1));
        drop(busy);
        worker.join().unwrap();
        assert!(deferred.unwrap());
        let owner = world.bind_mutations().unwrap();
        assert!(world.try_updates(&owner).unwrap().is_some());
    }

    #[test]
    fn busy_generation_preserves_move_edit_and_mode_order_while_ticks_continue() {
        use crate::blocks::{packets::BlockPacket, BlockOwner, GameAction};
        use crate::gameplay::GameMode;
        use crate::world::Movement;
        use std::time::Duration;

        let (world, _) = world();
        world.try_chunk_payload(0, 0).unwrap();
        let server = ServerState::with_world(world.clone());
        let player = server.join("Builder", [1; 16]);
        server.add_op(&player.name);
        let mut view = PlayerView::new(9., 65., 0.5);
        view.game_mode = GameMode::Creative;
        player.initialize_view(&view);
        player.publish_delivery(0, &[(0, 0)].into());
        let mut owner = BlockOwner::new(&server).unwrap();
        let submit = |action| server.blocks.submit(&server, &player, action).unwrap();
        let loaded = submit(GameAction::Loaded);
        owner.tick(&server).unwrap();
        loaded.try_recv().unwrap().unwrap();
        let pos = BlockPos::new(0, 64, 0);
        let moved = submit(GameAction::Move(Movement {
            position: Some([0.5, 65., 0.5]),
            rotation: None,
            flags: 0,
        }));
        let edit = submit(GameAction::Block(BlockPacket::Action {
            action: 0,
            pos,
            face: 1,
            sequence: 9,
        }));
        let mode = submit(GameAction::Mode(GameMode::Survival));
        let (held_tx, held_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let generation = world.clone();
        let worker = thread::spawn(move || {
            let _busy = generation.inner.generation.level_access().unwrap();
            held_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        held_rx.recv().unwrap();
        for _ in 0..4 {
            owner.tick(&server).unwrap();
        }
        moved.try_recv().unwrap().unwrap();
        let before = player.context();
        assert_eq!(before.position, [0.5, 65., 0.5]);
        assert!(before.grounded);
        assert_eq!(before.game_mode, GameMode::Creative);
        assert_eq!(world.blocks().loaded_block(pos), Some(block_state::STONE));
        for reply in [&edit, &mode] {
            assert!(matches!(reply.try_recv(), Err(mpsc::TryRecvError::Empty)));
        }
        release_tx.send(()).unwrap();
        worker.join().unwrap();
        for _ in 0..2 {
            owner.tick(&server).unwrap();
        }
        edit.try_recv().unwrap().unwrap();
        mode.try_recv().unwrap().unwrap();
        assert_eq!(world.blocks().loaded_block(pos), Some(block_state::AIR));
        assert_eq!(player.context().game_mode, GameMode::Survival);
        owner.finish(&server).unwrap();
    }

    #[test]
    fn completing_an_older_save_preserves_newer_dirty_data_and_inert_pending_tags() {
        let directory = Directory::new();
        let store = ChunkStore::at(&directory.0);
        store.prepare_world(0).unwrap();
        let original = column();
        store.save(0, 0, &original).unwrap();
        let world = World::open(0, store.clone()).unwrap();
        world.try_chunk(0, 0).unwrap();
        let owner = world.bind_mutations().unwrap();
        let pos = BlockPos::new(0, 64, 0);
        world
            .edit_loaded_block(&owner, pos, block_state::STONE, block_state::DIRT)
            .unwrap();
        let old = world
            .try_updates(&owner)
            .unwrap()
            .unwrap()
            .dirty_snapshot()
            .unwrap();
        world
            .edit_loaded_block(&owner, pos, block_state::DIRT, block_state::DIAMOND_BLOCK)
            .unwrap();
        let mut save = crate::chunk_store::SaveBatch::begin(&store, world.seed()).unwrap();
        old.stage(&mut save).unwrap();
        save.commit().unwrap();
        world.complete_dirty_save(&owner, &old).unwrap();
        assert_eq!(
            store.load(0, 0).unwrap().unwrap().get(0, 64, 0),
            Some(block_state::DIRT)
        );
        assert_eq!(
            world.loaded_block(pos).unwrap(),
            Some(block_state::DIAMOND_BLOCK)
        );
        assert_eq!(world.inner.dirty_chunks.lock().unwrap().len(), 1);
        assert_eq!(world.flush_dirty_chunks(&owner).unwrap(), 1);
        let saved = store.load(0, 0).unwrap().unwrap();
        assert_eq!(saved.get(0, 64, 0), Some(block_state::DIAMOND_BLOCK));
        assert_eq!(
            saved.pending_block_entities(),
            original.pending_block_entities()
        );
        assert!(world.inner.dirty_chunks.lock().unwrap().is_empty());
    }

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let parent = std::env::temp_dir().join("opencode");
            std::fs::create_dir_all(&parent).unwrap();
            let path = parent.join(format!(
                "bcore-block-mutation-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                std::fs::remove_dir_all(&self.0).unwrap();
            }
        }
    }

    #[test]
    fn mutation_ownership_rejects_a_second_thread_and_foreign_world_token() {
        let (world, _) = world();
        let owner = world.bind_mutations().unwrap();
        assert!(world.bind_mutations().is_err());
        let other = world.clone();
        assert!(thread::spawn(move || other.bind_mutations().is_err())
            .join()
            .unwrap());
        let foreign = World::in_memory(0);
        let foreign_owner = foreign.bind_mutations().unwrap();
        assert!(world
            .edit_loaded_block(
                &foreign_owner,
                BlockPos::new(0, 64, 0),
                block_state::STONE,
                block_state::AIR
            )
            .is_err());
        assert_eq!(
            world.loaded_block(BlockPos::new(0, 64, 0)).unwrap(),
            Some(block_state::STONE)
        );
        drop(owner);
        assert!(world.bind_mutations().is_ok());
    }

    #[test]
    fn canonical_level_edit_invalidates_payloads_preserves_pending_tags_and_updates_heightmaps() {
        let (world, column) = world();
        world.cache_column(0, 0, &column);
        let before = world.cached_payload(0, 0).unwrap();
        let progress = world.generation_progress(0, 0).unwrap();
        let level = world
            .request_native_chunk(0, 0, ChunkStatus::Full, false)
            .unwrap()
            .unwrap();
        let owner = world.bind_mutations().unwrap();
        let pos = BlockPos::new(1, 75, 1);
        let edited = world
            .edit_loaded_block(&owner, pos, block_state::AIR, block_state::DIAMOND_BLOCK)
            .unwrap()
            .unwrap();
        assert_eq!(edited.changed_chunks, [ChunkPos::new(0, 0)]);
        assert!(world.cached_payload(0, 0).is_none());
        assert_eq!(world.generation_progress(0, 0).unwrap(), progress);
        let view = level.view().unwrap();
        assert_eq!(view.chunk.get(1, 75, 1), Some(block_state::DIAMOND_BLOCK));
        assert!(view.chunk.worldgen_heightmaps().is_none());
        assert!(view.chunk.light().is_none());
        assert_eq!(
            view.chunk.pending_block_entities(),
            column.pending_block_entities()
        );
        let mut expected = column.clone();
        expected.set(1, 75, 1, block_state::DIAMOND_BLOCK);
        assert_eq!(ChunkColumn::from_generated(&view.chunk), expected);
        assert_ne!(world.try_chunk_payload(0, 0).unwrap(), before);
        assert_eq!(world.flush_dirty_chunks(&owner).unwrap(), 1);
        assert!(world.inner.dirty_chunks.lock().unwrap().is_empty());
        world.native_requests().unwrap().shutdown();
    }

    #[test]
    fn rejected_compare_state_be_registry_position_and_unloaded_edits_preserve_all_data() {
        let (world, column) = world();
        let owner = world.bind_mutations().unwrap();
        assert!(world
            .edit_loaded_block(
                &owner,
                BlockPos::new(0, 64, 0),
                block_state::DIRT,
                block_state::AIR
            )
            .unwrap()
            .is_none());
        assert!(world
            .edit_loaded_block(
                &owner,
                BlockPos::new(3, 70, 3),
                block_state::CHEST,
                block_state::AIR
            )
            .is_err());
        assert!(world
            .edit_loaded_block(
                &owner,
                BlockPos::new(0, 64, 0),
                block_state::STONE,
                block_state::CHEST
            )
            .is_err());
        assert!(world
            .edit_loaded_block(
                &owner,
                BlockPos::new(0, 320, 0),
                block_state::AIR,
                block_state::STONE
            )
            .is_err());
        assert!(world
            .edit_loaded_block(
                &owner,
                BlockPos::new(0, 64, 0),
                block_state::STONE,
                bcore_registry::BLOCK_STATE_COUNT as u32
            )
            .is_err());
        assert!(world
            .edit_loaded_block(
                &owner,
                BlockPos::new(1600, 64, 0),
                block_state::AIR,
                block_state::STONE
            )
            .is_err());
        assert!(world.generation_progress(100, 0).unwrap().is_none());
        let current = world
            .inner
            .generation
            .chunk_snapshot(ChunkPos::new(0, 0))
            .unwrap()
            .unwrap();
        assert_eq!(
            encode_chunk(0, 0, &ChunkColumn::from_generated(&current)),
            encode_chunk(0, 0, &column)
        );
        assert!(world.inner.dirty_chunks.lock().unwrap().is_empty());
    }

    #[test]
    fn failed_dirty_save_keeps_original_bytes_and_retries_without_losing_pending_membership() {
        let directory = Directory::new();
        let store = ChunkStore::at(&directory.0);
        store.prepare_world(0).unwrap();
        let column = column();
        store.save(0, 0, &column).unwrap();
        let world = World::open(0, store.clone()).unwrap();
        world.try_chunk(0, 0).unwrap();
        let original = std::fs::read(store.chunk_path(0, 0)).unwrap();
        let owner = world.bind_mutations().unwrap();
        world
            .edit_loaded_block(
                &owner,
                BlockPos::new(0, 64, 0),
                block_state::STONE,
                block_state::DIAMOND_BLOCK,
            )
            .unwrap()
            .unwrap();
        let retained = directory.0.join("retained-chunks");
        std::fs::rename(directory.0.join("chunks"), &retained).unwrap();
        std::fs::write(directory.0.join("chunks"), b"blocked directory").unwrap();
        assert!(world.flush_dirty_chunks(&owner).is_err());
        assert_eq!(world.inner.dirty_chunks.lock().unwrap().len(), 1);
        assert_eq!(
            std::fs::read(retained.join(store.chunk_path(0, 0).file_name().unwrap())).unwrap(),
            original
        );
        std::fs::remove_file(directory.0.join("chunks")).unwrap();
        std::fs::rename(retained, directory.0.join("chunks")).unwrap();
        assert_eq!(world.flush_dirty_chunks(&owner).unwrap(), 1);
        let mut expected = column;
        expected.set(0, 64, 0, block_state::DIAMOND_BLOCK);
        assert_eq!(store.load(0, 0).unwrap().unwrap(), expected);
        assert_eq!(
            World::open(0, store).unwrap().try_chunk(0, 0).unwrap().0,
            expected
        );
    }

    #[test]
    fn first_chunk_delivery_subscribes_before_an_edit_can_queue_its_correction() {
        struct PausedWriter {
            started: Option<mpsc::Sender<()>>,
            edited: mpsc::Receiver<()>,
            bytes: Vec<u8>,
        }
        impl Write for PausedWriter {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.started.take().unwrap().send(()).unwrap();
                self.edited.recv().unwrap();
                self.bytes.extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (world, column) = world();
        let original = world.cache_column(0, 0, &column).payload;
        let server = Arc::new(ServerState::with_world(world.clone()));
        let player = server.join("Viewer", [1; 16]);
        let (start_tx, start_rx) = mpsc::channel();
        let (edited_tx, edited_rx) = mpsc::channel();
        let running = Arc::clone(&server);
        let worker = thread::spawn(move || {
            let owner = running.world().bind_mutations().unwrap();
            start_rx.recv().unwrap();
            assert!(running.players()[0].context().loaded.contains(&(0, 0)));
            let pos = BlockPos::new(0, 64, 0);
            running
                .world()
                .edit_loaded_block(&owner, pos, block_state::STONE, block_state::DIAMOND_BLOCK)
                .unwrap()
                .unwrap();
            running.send_to_chunk(
                pos.chunk(),
                None,
                &crate::blocks::packets::encode_block_update(pos, block_state::DIAMOND_BLOCK),
            );
            edited_tx.send(()).unwrap();
        });
        let mut view = PlayerView::new(0.5, 65.0, 0.5).with_view_distance(0);
        let mut writer = PausedWriter {
            started: Some(start_tx),
            edited: edited_rx,
            bytes: Vec::new(),
        };
        assert_eq!(
            view.stream_chunks_from_with(&mut writer, &world, |view, loaded| player
                .publish_delivery(view.terrain_epoch, loaded))
                .unwrap(),
            1
        );
        worker.join().unwrap();
        let mut frames = Cursor::new(writer.bytes);
        let mut terrain = None;
        while frames.position() < frames.get_ref().len() as u64 {
            let (id, body) = crate::packet::read_frame(&mut frames).unwrap();
            if id == crate::world::CB_MAP_CHUNK {
                terrain = Some(body);
            }
        }
        assert_eq!(terrain.unwrap(), *original);
        assert_eq!(
            player.outbox.drain(),
            crate::blocks::packets::encode_block_update(
                BlockPos::new(0, 64, 0),
                block_state::DIAMOND_BLOCK
            )
        );
        assert_ne!(world.try_chunk_payload(0, 0).unwrap(), *original);
    }
}
