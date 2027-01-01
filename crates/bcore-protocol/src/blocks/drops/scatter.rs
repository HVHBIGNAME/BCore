//! Level draws determine slot positions, splits and scatter. Block rewards
//! also need a separate source for the item constructor's lateral motion.
use crate::chunk_store::ChunkStoreVersion;
use bcore_worldgen::block_entity::ChestSlots;
use bcore_worldgen::loot::{LegacyRandom, LootRng};

use super::{stack, BlockPos, Drop, Drops, ItemStack, Position, DROP_LIMIT};

#[derive(Clone)]
pub(super) struct Scatter {
    version: ChunkStoreVersion,
    level: LegacyRandom,
    item: LegacyRandom,
}

impl Default for Scatter {
    fn default() -> Self {
        Self::new(0, ChunkStoreVersion::V26_2)
    }
}

struct Spawn {
    position: Position,
    motion: [f64; 3],
    stack: ItemStack,
    delay: u8,
}

impl Spawn {
    fn into_drop(self) -> Drop {
        Drop::new(self.position, self.motion, self.stack, self.delay)
    }
}

pub(in crate::blocks) struct ChestDrops {
    next: Scatter,
    items: Vec<Spawn>,
}

impl Scatter {
    #[cfg(test)]
    pub(super) fn states(&self) -> [u64; 2] {
        [self.level.state(), self.item.state()]
    }

    pub(super) fn new(seed: i64, version: ChunkStoreVersion) -> Self {
        Self {
            version,
            level: LegacyRandom::new(seed ^ 0x44524f5053),
            item: LegacyRandom::new(seed ^ 0x4954454d),
        }
    }

    fn reward(&mut self, pos: BlockPos, item: u32, enabled: bool) -> Option<Spawn> {
        let position = Position {
            x: f64::from(pos.x) + 0.25 + self.level.next_double() * 0.5,
            y: f64::from(pos.y) + 0.125 + self.level.next_double() * 0.5,
            z: f64::from(pos.z) + 0.25 + self.level.next_double() * 0.5,
        };
        // Block.popResource samples the location before the rule guard. Only
        // constructing an item consumes its independent velocity draws.
        if !enabled {
            return None;
        }
        let mut lateral = || self.item.next_double() * 0.2 - 0.1;
        Some(Spawn {
            position,
            motion: [lateral(), 0.2, lateral()],
            stack: stack::plain_for(self.version, item, 1).expect("validated mining binding"),
            delay: 10,
        })
    }

    fn container(&mut self, pos: BlockPos, slots: &ChestSlots, limit: usize) -> Option<Vec<Spawn>> {
        let mut items = Vec::new();
        let rng = &mut self.level;
        for slot in slots {
            // Even an empty slot consumes its three position draws.
            let position = Position {
                x: f64::from(pos.x) + rng.next_double() * 0.75 + 0.125,
                y: f64::from(pos.y) + rng.next_double() * 0.75,
                z: f64::from(pos.z) + rng.next_double() * 0.75 + 0.125,
            };
            let Some(stack) = slot else { continue };
            if !stack::admitted(stack) {
                return None;
            }
            let mut remaining = stack.count();
            while remaining > 0 {
                if items.len() == limit {
                    return None;
                }
                let count = remaining.min(10 + rng.next_int(21));
                remaining -= count;
                let mut triangle =
                    || (rng.next_double() - rng.next_double()) * (2.297 * f64::from(0.05f32));
                items.push(Spawn {
                    position,
                    motion: [triangle(), 0.2 + triangle(), triangle()],
                    stack: stack.with_count(count),
                    delay: 0,
                });
            }
        }
        Some(items)
    }
}

impl Drops {
    pub(in crate::blocks) fn mined(&mut self, pos: BlockPos, item: u32, block_drops: bool) {
        if let Some(spawn) = self.scatter.reward(pos, item, block_drops) {
            self.add(spawn.into_drop());
        }
    }

    /// No UUID, entity ID or live RNG draw escapes an unsuccessful Level edit.
    pub(in crate::blocks) fn prepare_chest(
        &self,
        pos: BlockPos,
        slots: &ChestSlots,
        reward: Option<u32>,
        block_drops: bool,
    ) -> Option<ChestDrops> {
        let capacity = DROP_LIMIT
            .checked_sub(self.items.len() + usize::from(block_drops && reward.is_some()))?;
        let mut next = self.scatter.clone();
        let mut items = next.container(pos, slots, capacity)?;
        if let Some(spawn) = reward.and_then(|item| next.reward(pos, item, block_drops)) {
            items.push(spawn);
        }
        Some(ChestDrops { next, items })
    }

    pub(in crate::blocks) fn commit_chest(&mut self, batch: ChestDrops) {
        self.scatter = batch.next;
        for spawn in batch.items {
            self.add(spawn.into_drop());
        }
    }
}

#[cfg(test)]
mod tests;
