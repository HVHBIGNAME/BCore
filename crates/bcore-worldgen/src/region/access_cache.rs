use std::collections::{BTreeMap, BTreeSet};

use bcore_core::ChunkPos;

use crate::generation::graph::{chessboard_distance, ChunkStatus, ChunkStep};

// Largest direct dependency radius in the current generation pyramid.
const MAX_RADIUS: usize = 8;

#[derive(Clone, Copy, Default)]
pub(super) struct AccessMetadata {
    pub allowed: Option<ChunkStatus>,
    pub available: Option<ChunkStatus>,
    pub converted: bool,
    pub writable: bool,
}

/// Source-local eligibility only; canonical chunks and their effects stay live.
/// The source's status and conversion snapshots cannot change during its stage.
pub(super) struct AccessCache {
    min_x: i64,
    min_z: i64,
    side: usize,
    cells: Box<[AccessMetadata]>,
}

impl AccessCache {
    pub fn new(
        source: ChunkPos,
        step: &ChunkStep,
        available: &BTreeMap<(i32, i32), ChunkStatus>,
        converted: &BTreeSet<(i32, i32)>,
    ) -> Self {
        let radius = step.direct.radius();
        assert!(
            radius <= MAX_RADIUS,
            "source dependency radius exceeds metadata cache limit"
        );
        let side = if step.direct.by_radius.is_empty() {
            0
        } else {
            radius * 2 + 1
        };
        let min_x = i64::from(source.x) - radius as i64;
        let min_z = i64::from(source.z) - radius as i64;
        let mut cells = vec![AccessMetadata::default(); side * side].into_boxed_slice();
        for (index, cell) in cells.iter_mut().enumerate() {
            let x = i32::try_from(min_x + (index % side) as i64);
            let z = i32::try_from(min_z + (index / side) as i64);
            let (Ok(x), Ok(z)) = (x, z) else {
                // Windows at coordinate limits have unreachable cells, not wrapped neighbours.
                continue;
            };
            let distance = chessboard_distance(source, ChunkPos::new(x, z));
            let allowed = step.direct.at_radius(distance as usize);
            let actual = available.get(&(x, z)).copied();
            let converted = converted.contains(&(x, z));
            let writable = !converted
                && step.block_state_write_radius >= 0
                && distance <= step.block_state_write_radius as u32
                && allowed
                    .zip(actual)
                    .is_some_and(|(required, actual)| actual >= required);
            *cell = AccessMetadata {
                allowed,
                available: actual,
                converted,
                writable,
            };
        }
        Self {
            min_x,
            min_z,
            side,
            cells,
        }
    }

    pub fn get(&self, pos: ChunkPos) -> Option<AccessMetadata> {
        let x = i64::from(pos.x) - self.min_x;
        let z = i64::from(pos.z) - self.min_z;
        if x < 0 || z < 0 || x >= self.side as i64 || z >= self.side as i64 {
            return None;
        }
        self.cells.get(z as usize * self.side + x as usize).copied()
    }
}
