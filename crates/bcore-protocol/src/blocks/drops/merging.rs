//! Visit candidates in entity insertion order. A merge consumes one entire
//! stack; partially filling a neighbour would change subsequent searches.
use super::{BlockPos, Drop, Drops};
use crate::chunk_store::ChunkStoreVersion;

impl Drop {
    pub(super) fn can_merge(&self) -> bool {
        !self.waiting_for_chunk && self.alive() && self.stack.count() < self.stack.max_stack_size()
    }

    fn merge(&mut self, other: &mut Self) -> bool {
        let total = self.stack.count() + other.stack.count();
        if total > self.stack.max_stack_size()
            || self.entity.owner != other.entity.owner
            || !self.stack.same_item_and_components(&other.stack)
        {
            return false;
        }
        let (keep, remove) = if self.stack.count() > other.stack.count() {
            (self, other)
        } else {
            (other, self)
        };
        keep.stack = keep.stack.with_count(total);
        keep.delay = keep.delay.max(remove.delay);
        keep.entity.age = keep.entity.age.min(remove.entity.age);
        remove.stack = remove.stack.with_count(0);
        true
    }
}

impl Drops {
    pub(super) fn tick_one(
        &mut self,
        i: usize,
        version: ChunkStoreVersion,
        block: impl Fn(BlockPos) -> Option<u32>,
    ) -> bool {
        let (before, rest) = self.items.split_at_mut(i);
        let (current, after) = rest.split_first_mut().expect("item index");
        if current.waiting_for_chunk || current.stack.is_empty() {
            return false;
        }
        let searched = current.advance(version, block);
        if searched {
            let bounds = current.body().inflated(0.5, 0.);
            for other in before.iter_mut().chain(after) {
                if bounds.intersects_entity(other.body())
                    && other.can_merge()
                    && current.merge(other)
                {
                    self.changed = true;
                    if !current.can_merge() {
                        break;
                    }
                }
            }
        }
        current.entity.age += 1;
        searched
    }
}

#[cfg(test)]
mod tests;
