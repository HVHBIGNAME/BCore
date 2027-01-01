use bcore_core::BlockPos;

use super::state::{relative, ChestState};
use super::{local, ChestKind, LevelAccess};

/// The order used by CompoundContainer: RIGHT precedes LEFT for all facings.
/// A lone half can still open as 27 slots. Its sound follows its block state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChestLayout {
    first: BlockPos,
    second: Option<BlockPos>,
    kind: ChestKind,
    sound_end: Option<BlockPos>,
}

impl ChestLayout {
    pub fn single(pos: BlockPos) -> Self {
        Self {
            first: pos,
            second: None,
            kind: ChestKind::Normal,
            sound_end: Some(pos),
        }
    }

    pub fn first(self) -> BlockPos {
        self.first
    }

    pub fn second(self) -> Option<BlockPos> {
        self.second
    }

    pub fn kind(self) -> ChestKind {
        self.kind
    }

    pub fn positions(self) -> impl Iterator<Item = BlockPos> {
        std::iter::once(self.first).chain(self.second)
    }

    pub fn slot_count(self) -> usize {
        if self.second.is_some() {
            54
        } else {
            27
        }
    }

    pub fn sound_center(self) -> Option<[f64; 3]> {
        let end = self.sound_end?;
        let mid = |a: i32, b: i32| (f64::from(a) + f64::from(b) + 1.) * 0.5;
        Some([
            mid(self.first.x, end.x),
            mid(self.first.y, end.y),
            mid(self.first.z, end.z),
        ])
    }

    /// `block` distinguishes an unavailable column (None) from a loaded air
    /// block. A missing partner column cannot safely turn a pair into a single.
    pub fn resolve(
        pos: BlockPos,
        block: impl Fn(BlockPos) -> Option<u32>,
        present: impl Fn(BlockPos) -> bool,
        blocked: impl Fn(BlockPos) -> bool,
    ) -> Option<Self> {
        let state = ChestState::read(block(pos)?)?;
        let kind = state.kind;
        if !present(pos) || blocked(pos) {
            return None;
        }
        let single = Self {
            kind,
            ..Self::single(pos)
        };
        let Some(direction) = state.partner else {
            return Some(single);
        };
        let left = state.left();
        let other = relative(pos, direction)?;
        let neighbor = ChestState::read(block(other)?);
        let orphan = Self {
            sound_end: (!left).then_some(other),
            ..single
        };
        if !neighbor.is_some_and(|n| {
            n.kind == kind && n.facing == state.facing && n.partner == Some(direction.opposite())
        }) {
            return Some(orphan);
        }
        if blocked(other) {
            return None;
        }
        if !present(other) {
            return Some(orphan);
        }
        let (first, second) = if left { (other, pos) } else { (pos, other) };
        Some(Self {
            first,
            second: Some(second),
            kind,
            sound_end: Some(second),
        })
    }
}

impl LevelAccess<'_> {
    /// This lookup never materializes a pending block entity or requests terrain.
    pub fn chest_layout(
        &self,
        pos: BlockPos,
        blocked: impl Fn(BlockPos) -> bool,
    ) -> Option<ChestLayout> {
        ChestLayout::resolve(
            pos,
            |p| self.block(p),
            |p| {
                self.state
                    .region
                    .owned_chunk_ref(p.chunk())
                    .is_some_and(|chunk| {
                        let key = local(p);
                        chunk.block_entities.contains_key(&key)
                            || chunk.feature_block_entities.contains_key(&key)
                            || chunk.pending_block_entities.contains_key(&key)
                    })
            },
            blocked,
        )
    }
}
