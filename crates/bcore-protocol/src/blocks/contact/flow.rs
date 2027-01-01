//! Fluid currents in published Overworld blocks. Sampling never schedules a
//! tick or requests a neighbor from the chunk generator.
use super::{
    catalog, collision, surface, Aabb, BlockPos, ChunkStoreVersion, Direction, Fluid, FLUID_INSET,
    MAX_Y, MIN_Y,
};
use bcore_registry::block_state::AIR;
use bcore_worldgen::block_predicate::StateInfo;

const UP: BlockPos = BlockPos::new(0, 1, 0);
const EPSILON: f64 = 1.0e-5_f32 as f64;
const MIN_PUSH: f64 = 0.003 * 1.5;

fn squared([x, y, z]: [f64; 3]) -> f64 {
    x * x + y * y + z * z
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let length = squared(v).sqrt();
    if length < EPSILON {
        [0.; 3]
    } else {
        v.map(|c| c / length)
    }
}

fn barrier(version: ChunkStoreVersion, state: u32, info: StateInfo) -> bool {
    match version {
        ChunkStoreVersion::V26_2 => info.blocks_motion(),
        ChunkStoreVersion::V26_3 => {
            state != AIR
                && catalog()
                    .in_block_tag_26_3(state, "minecraft:blocks_fluid_flow")
                    .expect("published state and 777 flow tag")
        }
    }
}

fn falling(state: u32, info: StateInfo) -> bool {
    match Fluid::from_id(info.fluid) {
        Some((_, false)) => info.fluid_amount == 8,
        // Waterlogged copper grates expose a source with FALLING set.
        Some((Fluid::Water, true)) => {
            state != bcore_registry::block_state::WATER
                && catalog()
                    .block(state)
                    .expect("published fluid")
                    .0
                    .ends_with("copper_grate")
        }
        _ => false,
    }
}

fn wall(state: u32, info: StateInfo, face: Direction) -> bool {
    info.sturdy(face)
        && !matches!(
            catalog().block(state).expect("published face").0,
            "minecraft:ice" | "minecraft:frosted_ice"
        )
}

/// A gradient uses the cell's own height even if a second cell of the same
/// liquid above it makes its surface full for buoyancy.
fn gradient(
    version: ChunkStoreVersion,
    pos: BlockPos,
    state: u32,
    block: impl Fn(BlockPos) -> Option<u32>,
) -> Option<[f64; 3]> {
    let states = catalog();
    let info = states.info(state).ok()?;
    let (kind, _) = Fluid::from_id(info.fluid)?;
    let height = |s: StateInfo| f32::from(s.fluid_amount) / 9.;
    let same = |s: StateInfo| Fluid::from_id(s.fluid).is_some_and(|(other, _)| other == kind);
    let mut downhill = [0.; 3];
    let falls = falling(state, info);
    let mut down = false;
    for face in Direction::HORIZONTAL {
        let (dx, _, dz) = face.step((0, 0, 0));
        let neighbor = pos + BlockPos::new(dx, 0, dz);
        let id = block(neighbor)?;
        let side = states.info(id).ok()?;
        if falls && !down {
            let solid = |id, s| !same(s) && wall(id, s, face);
            let top = block(neighbor + UP)?;
            down = solid(id, side) || solid(top, states.info(top).ok()?);
        }
        let diff = if same(side) {
            height(info) - height(side)
        } else if side.fluid == 0 && !barrier(version, id, side) {
            let below = states.info(block(neighbor - UP)?).ok()?;
            if !same(below) {
                continue;
            }
            height(info) - (height(below) - 8.0_f32 / 9.)
        } else {
            continue;
        };
        downhill[0] += f64::from(dx) * f64::from(diff);
        downhill[2] += f64::from(dz) * f64::from(diff);
    }
    if down {
        downhill = unit(downhill);
        downhill[1] = -6.;
    }
    Some(unit(downhill))
}

#[derive(Default)]
pub(in crate::blocks) struct Currents {
    pub(in crate::blocks) depth: [f64; 2],
    sum: [[f64; 3]; 2],
}

impl Currents {
    fn add(&mut self, kind: Fluid, depth: f64, direction: [f64; 3]) {
        let index = usize::from(kind == Fluid::Lava);
        self.depth[index] = self.depth[index].max(depth);
        // Each shallow cell uses the deepest contact seen so far for its tag.
        let scale = if self.depth[index] < 0.4 {
            self.depth[index]
        } else {
            1.
        };
        for (sum, d) in self.sum[index].iter_mut().zip(direction) {
            *sum += d * scale;
        }
    }

    /// Items normalize the accumulated current. Lava sees the velocity after
    /// water has been applied when the body straddles both fluids.
    pub(in crate::blocks) fn push_item(&self, mut velocity: [f64; 3]) -> [f64; 3] {
        for (sum, speed) in self.sum.into_iter().zip([0.014, 0.0023333333333333335]) {
            if squared(sum) < EPSILON {
                continue;
            }
            let mut boost = unit(sum).map(|v| v * speed);
            if velocity[0].abs() < 0.003
                && velocity[2].abs() < 0.003
                && squared(boost).sqrt() < MIN_PUSH
            {
                boost = unit(boost).map(|v| v * MIN_PUSH);
            }
            for (v, push) in velocity.iter_mut().zip(boost) {
                *v += push;
            }
        }
        velocity
    }
}

/// The inset decides contact. Depth starts at the original body floor.
pub(in crate::blocks) fn sample(
    body: Aabb,
    version: ChunkStoreVersion,
    block: impl Fn(BlockPos) -> Option<u32>,
) -> Option<Currents> {
    let inner = body.inflated(-FLUID_INSET, -FLUID_INSET);
    let [min, max] = inner.cell_limits();
    let read = |pos: BlockPos| {
        if (MIN_Y..=MAX_Y).contains(&pos.y) {
            block(pos)
        } else {
            Some(AIR)
        }
    };
    let mut currents = Currents::default();
    let mut checked = false;
    for x in min.x..=max.x {
        for y in min.y.max(MIN_Y)..=max.y.min(MAX_Y) {
            for z in min.z..=max.z {
                let pos = BlockPos::new(x, y, z);
                let state = read(pos)?;
                if !collision::cell(version, state)?.fluid {
                    continue;
                }
                if !checked {
                    // The native query requires FULL columns one cell beyond the
                    // horizontal bounds, including diagonals. A missing border
                    // disables this fluid update without inventing an air cell.
                    for bx in [min.x - 1, max.x + 1] {
                        for bz in [min.z - 1, max.z + 1] {
                            let corner = BlockPos::new(bx, y, bz);
                            if corner.chunk() != pos.chunk() && read(corner).is_none() {
                                return Some(Currents::default());
                            }
                        }
                    }
                    checked = true;
                }
                let liquid = surface(version, state, read(pos + UP)?)?;
                let top = f64::from(y) + f64::from(liquid.height);
                if inner.bottom() <= top {
                    currents.add(
                        liquid.kind,
                        top - body.bottom(),
                        gradient(version, pos, state, read)?,
                    );
                }
            }
        }
    }
    Some(currents)
}

#[cfg(test)]
pub(in crate::blocks) mod tests;
