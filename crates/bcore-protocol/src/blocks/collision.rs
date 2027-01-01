//! Static, empty-context voxel shapes from the two pinned servers. Dynamic
//! shapes and per-position offsets are explicitly excluded from this table.
use std::sync::OnceLock;

use bcore_core::BlockPos;
use serde::Deserialize;

use super::contact::Hazard;
use super::drops::ItemSurface;
use crate::chunk::{MAX_Y, MIN_Y};
use crate::chunk_store::ChunkStoreVersion;

const EPSILON: f64 = 1.0e-7;
const CAPTURE: &[u8] = include_bytes!("../../data/collision_26_3.json");
pub(super) const ENVIRONMENT: &[u8] = include_bytes!("../../data/environment_26_3.json");

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub(super) struct Aabb([f64; 6]);

impl Aabb {
    pub fn at([x, y, z]: [f64; 3], width: f64, height: f64) -> Self {
        let half = width * 0.5;
        Self([x - half, y, z - half, x + half, y + height, z + half])
    }

    pub fn inflated(mut self, horizontal: f64, vertical: f64) -> Self {
        for (i, amount) in [horizontal, vertical, horizontal].into_iter().enumerate() {
            self.0[i] -= amount;
            self.0[i + 3] += amount;
        }
        self
    }

    pub fn intersects(self, other: Self) -> bool {
        (0..3).all(|a| self.overlaps(a, other))
    }

    /// Entity queries use strict overlap without voxel clipping tolerance.
    pub fn intersects_entity(self, other: Self) -> bool {
        (0..3).all(|i| self.0[i] < other.0[i + 3] && self.0[i + 3] > other.0[i])
    }

    pub fn cells(self) -> impl Iterator<Item = BlockPos> {
        let [x, y, z, end_x, end_y, end_z] = self.0;
        (y.floor() as i32..end_y.ceil() as i32).flat_map(move |by| {
            (z.floor() as i32..end_z.ceil() as i32).flat_map(move |bz| {
                (x.floor() as i32..end_x.ceil() as i32).map(move |bx| BlockPos::new(bx, by, bz))
            })
        })
    }

    /// Inclusive cell limits. Fluid accumulation uses X/Y/Z order, while
    /// inside-block contacts use the order of `cells` above.
    pub fn cell_limits(self) -> [BlockPos; 2] {
        let [x, y, z, end_x, end_y, end_z] = self.0;
        [
            BlockPos::new(x.floor() as i32, y.floor() as i32, z.floor() as i32),
            BlockPos::new(
                end_x.ceil() as i32 - 1,
                end_y.ceil() as i32 - 1,
                end_z.ceil() as i32 - 1,
            ),
        ]
    }

    pub fn intersects_cell(self, pos: BlockPos) -> bool {
        self.intersects(Self([0., 0., 0., 1., 1., 1.]).translated(pos))
    }

    pub fn swept_axis(mut self, axis: usize, distance: f64) -> Self {
        self.0[axis] += distance.min(0.);
        self.0[axis + 3] += distance.max(0.);
        self
    }

    pub fn bottom(self) -> f64 {
        self.0[1]
    }

    pub fn entry_distance(self, pos: BlockPos, axis: usize, delta: f64, height: f32) -> f64 {
        let min = f64::from([pos.x, pos.y, pos.z][axis]);
        let gap = if delta > 0. {
            min - self.0[axis + 3]
        } else {
            self.0[axis] - (min + if axis == 1 { f64::from(height) } else { 1. })
        };
        gap.max(0.)
    }

    fn overlaps(self, axis: usize, other: Self) -> bool {
        self.0[axis + 3] > other.0[axis] + EPSILON && self.0[axis] < other.0[axis + 3] - EPSILON
    }

    pub fn offset(mut self, axis: usize, distance: f64) -> Self {
        self.0[axis] += distance;
        self.0[axis + 3] += distance;
        self
    }

    fn translated(self, pos: BlockPos) -> Self {
        self.offset(0, pos.x as f64)
            .offset(1, pos.y as f64)
            .offset(2, pos.z as f64)
    }

    fn clip(self, obstacles: &[Aabb], axis: usize, mut distance: f64) -> f64 {
        for &obstacle in obstacles {
            if distance.abs() < EPSILON {
                return 0.0;
            }
            if !self.overlaps((axis + 1) % 3, obstacle) || !self.overlaps((axis + 2) % 3, obstacle)
            {
                continue;
            }
            if distance > 0.0 {
                let gap = obstacle.0[axis] - self.0[axis + 3];
                if gap >= -EPSILON {
                    distance = distance.min(gap.max(0.0));
                }
            } else {
                let gap = obstacle.0[axis + 3] - self.0[axis];
                if gap <= EPSILON {
                    distance = distance.max(gap.min(0.0));
                }
            }
        }
        distance
    }
}

#[derive(Deserialize)]
struct NativeStates {
    jar_sha256: String,
    runs: Vec<(usize, i16)>,
    fluids: Vec<usize>,
    item: [f64; 2],
}

#[derive(Deserialize)]
struct Capture {
    shapes: Vec<Vec<Aabb>>,
    #[serde(rename = "26.2")]
    old: NativeStates,
    #[serde(rename = "26.3")]
    new: NativeStates,
}

#[derive(Deserialize)]
struct Environment {
    jar_sha256: String,
    predicates: Vec<(usize, u8)>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Cell {
    shape: i16,
    pub fluid: bool,
    pub hazard: Hazard,
    pub item_surface: ItemSurface,
    suffocating: bool,
}

impl Cell {
    pub fn intersects(self, pos: BlockPos, body: Aabb) -> bool {
        self.shape < 0
            || catalog()
                .boxes(self)
                .iter()
                .any(|shape| body.intersects(shape.translated(pos)))
    }

    pub fn suffocates(self, pos: BlockPos, eyes: Aabb) -> bool {
        self.suffocating
            && catalog()
                .boxes(self)
                .iter()
                .any(|shape| eyes.intersects(shape.translated(pos)))
    }
}

struct Catalog {
    shapes: Vec<Vec<Aabb>>,
    legacy: Vec<Cell>,
    current: Vec<Cell>,
}

impl NativeStates {
    fn expand(
        self,
        registry: &bcore_registry::VanillaRegistries,
        env: &Environment,
        shapes: usize,
    ) -> Vec<Cell> {
        assert_eq!(env.jar_sha256, registry.jar_sha256);
        let size = registry.states.len();
        assert_eq!(self.item, [0.25, 0.25]);
        let mut cells = Vec::with_capacity(size);
        for (last, shape) in self.runs {
            assert!(last >= cells.len() && last < size && (-1..shapes as i16).contains(&shape));
            cells.resize(
                last + 1,
                Cell {
                    shape,
                    ..Cell::default()
                },
            );
        }
        assert_eq!(cells.len(), size);
        for state in self.fluids {
            cells[state].fluid = true;
        }
        let mut start = 0;
        for &(last, flags) in &env.predicates {
            assert!(last >= start && last < size && flags <= 3);
            for i in start..=last {
                cells[i].suffocating = flags & 1 != 0;
                cells[i].hazard = Hazard::from_state(&registry.states[i]);
                cells[i].item_surface = ItemSurface::from_name(&registry.states[i].name);
            }
            start = last + 1;
        }
        assert_eq!(start, size);
        cells
    }
}

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let Capture { shapes, old, new } =
            serde_json::from_slice(CAPTURE).expect("static collision capture");
        assert_eq!(old.jar_sha256, bcore_registry::SERVER_JAR_SHA256);
        assert_eq!(new.jar_sha256, bcore_registry::SERVER_JAR_SHA256_26_3);
        #[derive(Deserialize)]
        struct Environments {
            #[serde(rename = "26.2")]
            old: Environment,
            #[serde(rename = "26.3")]
            new: Environment,
        }
        let env: Environments = serde_json::from_slice(ENVIRONMENT).expect("contact predicates");
        let legacy = old.expand(bcore_registry::vanilla(), &env.old, shapes.len());
        let native = new.expand(bcore_registry::vanilla_26_3(), &env.new, shapes.len());
        let current = (0..bcore_registry::WORLDGEN_STATE_COUNT)
            .map(|id| {
                let native_id = bcore_registry::remap_worldgen_state_to_26_3(id as u32)
                    .expect("mapped collision state");
                native[native_id as usize]
            })
            .collect();
        Catalog {
            shapes,
            legacy,
            current,
        }
    })
}

impl Catalog {
    fn cell(&self, version: ChunkStoreVersion, id: u32) -> Option<Cell> {
        let states = match version {
            ChunkStoreVersion::V26_2 => &self.legacy,
            ChunkStoreVersion::V26_3 => &self.current,
        };
        states.get(id as usize).copied()
    }

    fn boxes(&self, cell: Cell) -> &[Aabb] {
        if cell.shape < 0 {
            &[]
        } else {
            &self.shapes[cell.shape as usize]
        }
    }
}

pub(super) fn cell(version: ChunkStoreVersion, id: u32) -> Option<Cell> {
    catalog().cell(version, id)
}

#[derive(Debug)]
pub(super) struct Motion {
    pub delta: [f64; 3],
    /// Clipping can change which horizontal component is larger. Contact
    /// queries must walk the axes in the original resolution order.
    pub order: [usize; 3],
    pub grounded: bool,
    pub support: Option<u32>,
    pub inside: bool,
}

pub(super) fn axis_order(delta: [f64; 3]) -> [usize; 3] {
    if delta[0].abs() < delta[2].abs() {
        [1, 2, 0]
    } else {
        [1, 0, 2]
    }
}

/// Resolve Y first, then the larger horizontal component. Missing Level cells
/// intersecting the swept volume defer movement; this never generates chunks.
pub(super) fn sweep(
    version: ChunkStoreVersion,
    mut block: impl FnMut(BlockPos) -> Option<u32>,
    mut body: Aabb,
    desired: [f64; 3],
) -> Option<Motion> {
    if desired.iter().any(|v| !v.is_finite() || v.abs() > 10.0)
        || body
            .0
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 31_000_000.0)
    {
        return None;
    }
    let mut min = [0; 3];
    let mut max = [0; 3];
    let mut swept = body;
    for a in 0..3 {
        swept = swept.swept_axis(a, desired[a]);
        // Fences extend up to y + 1.5; other shapes extend by up to 0.25.
        let extra = if a == 1 { 0.5 } else { 0.25 };
        min[a] = (swept.0[a] - extra - EPSILON).floor() as i32;
        max[a] = (swept.0[a + 3] + 0.25).floor() as i32;
    }
    let table = catalog();
    let mut obstacles = Vec::new();
    let mut states = Vec::new();
    for y in min[1].max(MIN_Y)..=max[1].min(MAX_Y) {
        for z in min[2]..=max[2] {
            for x in min[0]..=max[0] {
                let pos = BlockPos::new(x, y, z);
                let Some(id) = block(pos) else {
                    if swept.intersects_cell(pos) {
                        return None;
                    }
                    continue;
                };
                let cell = table.cell(version, id)?;
                for &shape in table.boxes(cell) {
                    obstacles.push(shape.translated(pos));
                    states.push(id);
                }
            }
        }
    }
    let mut delta = desired;
    let order = axis_order(desired);
    for a in order {
        if delta[a] != 0.0 {
            delta[a] = body.clip(&obstacles, a, delta[a]);
            body = body.offset(a, delta[a]);
        }
    }
    let foot = body.offset(1, -1.0e-5);
    let distance = |shape: &Aabb| {
        let x = shape.0[0] + shape.0[3] - body.0[0] - body.0[3];
        let z = shape.0[2] + shape.0[5] - body.0[2] - body.0[5];
        x * x + z * z
    };
    let support = obstacles
        .iter()
        .zip(states)
        .filter(|(b, _)| b.0[4] <= body.0[1] + EPSILON && foot.intersects(**b))
        .min_by(|(a, _), (b, _)| distance(a).total_cmp(&distance(b)))
        .map(|(_, state)| state);
    Some(Motion {
        delta,
        order,
        grounded: support.is_some(),
        support,
        inside: obstacles.iter().any(|b| body.intersects(*b)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[derive(Deserialize)]
    struct Clip {
        axis: usize,
        bounds: Aabb,
        clipped: f64,
        distance: f64,
        state: u32,
    }

    #[test]
    fn paired_axis_clips_match_all_native_cases() {
        assert_eq!(
            format!("{:x}", Sha256::digest(CAPTURE)),
            "fb13a0f361133853c6a0746ac33c9133b109bc9de66da5a6c903c4d35441ab4e"
        );
        let data: serde_json::Value = serde_json::from_slice(CAPTURE).unwrap();
        let table = catalog();
        for v in [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3] {
            let cases: Vec<Clip> =
                serde_json::from_value(data[v.minecraft()]["clips"].clone()).unwrap();
            assert_eq!(cases.len(), 72);
            for c in cases {
                let id = if v == ChunkStoreVersion::V26_3 {
                    bcore_registry::remap_26_3_state_to_worldgen(c.state).unwrap()
                } else {
                    c.state
                };
                let actual =
                    c.bounds
                        .clip(table.boxes(table.cell(v, id).unwrap()), c.axis, c.distance);
                assert!(
                    (actual - c.clipped).abs() < 1e-12,
                    "{v:?} {} axis {} {actual} != {}",
                    c.state,
                    c.axis,
                    c.clipped
                );
            }
        }
    }

    #[test]
    fn falling_and_horizontal_motion_are_clipped_across_negative_chunk_edges() {
        use bcore_registry::block_state::{AIR, STONE};
        let world = |pos: BlockPos| {
            Some(if pos.y == 64 || pos.x == -17 {
                STONE
            } else {
                AIR
            })
        };
        for version in [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3] {
            let body = Aabb::at([-15.5, 66.0, 0.5], 0.25, 0.25);
            let movement = sweep(version, world, body, [-3.0, -2.0, 0.0]).unwrap();
            assert_eq!(movement.delta, [-0.375, -1.0, 0.0]);
            assert!(movement.grounded);
            assert!(sweep(version, |_| None, body, [0.0; 3]).is_none());
            assert!(sweep(version, world, body, [1.0e12, 0.0, 0.0]).is_none());
        }
    }
}
