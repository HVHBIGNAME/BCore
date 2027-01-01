//! Interactions with already delivered terrain. Empty collision geometry does
//! not imply an empty fluid state or an inert block (e.g. a mature berry bush).
use bcore_core::BlockPos;
use bcore_worldgen::block_predicate::{catalog, Direction};

use super::collision::{self, Aabb};
use super::{bindings, PlayerContext};
use crate::chunk::{MAX_Y, MIN_Y};
use crate::chunk_store::ChunkStoreVersion;
use crate::world_state::PublishedBlocks;

const BODY_INSET: f64 = 1.0e-5f32 as f64;
const FLUID_INSET: f64 = 0.001;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Hazard {
    #[default]
    None,
    Fire(u8),
    Campfire(u8),
    Cactus,
    BerryBush,
    Magma,
    Snow,
    Bubbles,
}

impl Hazard {
    pub fn from_state(state: &bcore_registry::BlockState) -> Self {
        match state.name.as_str() {
            "minecraft:fire" => Self::Fire(1),
            "minecraft:soul_fire" => Self::Fire(2),
            "minecraft:campfire" if state.properties["lit"] == "true" => Self::Campfire(1),
            "minecraft:soul_campfire" if state.properties["lit"] == "true" => Self::Campfire(2),
            "minecraft:cactus" => Self::Cactus,
            "minecraft:sweet_berry_bush" if state.properties["age"] != "0" => Self::BerryBush,
            "minecraft:magma_block" => Self::Magma,
            "minecraft:powder_snow" => Self::Snow,
            "minecraft:bubble_column" => Self::Bubbles,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fluid {
    Water,
    Lava,
}

impl Fluid {
    fn from_id(id: u32) -> Option<(Self, bool)> {
        // FLUID is shared. Every (type, amount, source) tuple is checked in
        // native state order for both versions, including waterlogged blocks.
        match id {
            1 => Some((Self::Water, false)),
            2 => Some((Self::Water, true)),
            3 => Some((Self::Lava, false)),
            4 => Some((Self::Lava, true)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Surface {
    kind: Fluid,
    height: f32,
    eye_height: f32,
}

fn surface(version: ChunkStoreVersion, state: u32, above: u32) -> Option<Surface> {
    let states = catalog();
    let info = states.info(state).ok()?;
    let (kind, source) = Fluid::from_id(info.fluid)?;
    let top = states.info(above).ok()?;
    let full = Fluid::from_id(top.fluid).is_some_and(|(other, _)| kind == other);
    let height = if full {
        1.
    } else {
        f32::from(info.fluid_amount) / 9.
    };
    // Only the 777 eye query fills the gap immediately below a solid ceiling.
    let eye_height = if version == ChunkStoreVersion::V26_3 && source && top.sturdy(Direction::Down)
    {
        1.
    } else {
        height
    };
    Some(Surface {
        kind,
        height,
        eye_height,
    })
}

/// Inside-block callbacks use the fluid AABB. Its top is summed in float
/// precision, and the buoyancy inset does not apply here.
pub(super) fn fluid_contact(
    version: ChunkStoreVersion,
    path: Aabb,
    pos: BlockPos,
    state: u32,
    above: u32,
) -> Option<(Fluid, f32)> {
    let fluid = surface(version, state, above)?;
    let top = f64::from(pos.y as f32 + fluid.height);
    (path.bottom() + 1.0e-7 < top).then_some((fluid.kind, fluid.height))
}

/// The inset decides contact. Depth itself starts at the original body floor.
/// Waterlogged blocks use the same fluid states as player contact.
pub(super) fn fluid_depths(
    body: Aabb,
    version: ChunkStoreVersion,
    block: impl Fn(BlockPos) -> Option<u32>,
) -> Option<[f64; 2]> {
    let inner = body.inflated(-FLUID_INSET, -FLUID_INSET);
    let mut depths = [0_f64; 2];
    for pos in inner.cells().filter(|p| (MIN_Y..=MAX_Y).contains(&p.y)) {
        let state = block(pos)?;
        if !collision::cell(version, state)?.fluid {
            continue;
        }
        let above = if pos.y == MAX_Y {
            bcore_registry::block_state::AIR
        } else {
            block(pos + BlockPos::new(0, 1, 0))?
        };
        let fluid = surface(version, state, above)?;
        let top = f64::from(pos.y) + f64::from(fluid.height);
        if inner.bottom() > top {
            continue;
        }
        let depth = top - body.bottom();
        let index = match fluid.kind {
            Fluid::Water => 0,
            Fluid::Lava => 1,
        };
        depths[index] = depths[index].max(depth);
    }
    Some(depths)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Touches {
    pub water: bool,
    pub lava: bool,
    pub fire: u8,
    pub campfire: u8,
    pub cactus: bool,
    pub berries: bool,
    pub snow: bool,
}

impl Touches {
    pub fn block(&mut self, hazard: Hazard, moving: bool) {
        match hazard {
            Hazard::Fire(n) => self.fire = self.fire.max(n),
            Hazard::Campfire(n) => self.campfire = self.campfire.max(n),
            Hazard::Cactus => self.cactus = true,
            Hazard::BerryBush if moving => self.berries = true,
            Hazard::Snow => self.snow = true,
            _ => {}
        }
    }

    pub fn liquid(self) -> bool {
        self.water || self.lava
    }

    pub fn moving_in_bush(delta: [f64; 3]) -> bool {
        delta[0].abs().max(delta[2].abs()) >= f64::from(0.003f32)
    }

    pub fn include(&mut self, other: Self) {
        self.water |= other.water;
        self.lava |= other.lava;
        self.fire = self.fire.max(other.fire);
        self.campfire = self.campfire.max(other.campfire);
        self.cactus |= other.cactus;
        self.berries |= other.berries;
        self.snow |= other.snow;
    }

    fn fluid(&mut self, kind: Fluid) {
        match kind {
            Fluid::Water => self.water = true,
            Fluid::Lava => self.lava = true,
        }
    }
}

/// Visit the clipped axes in resolution order. The caller selects relevant
/// cells, rejects repeated visits and handles simultaneous entries as a group.
pub(super) fn walk_contacts<T>(
    mut body: Aabb,
    delta: [f64; 3],
    order: [usize; 3],
    mut sample: impl FnMut(BlockPos, Aabb) -> Option<(f32, T)>,
    mut step: impl FnMut(&[(f64, T)]),
) {
    let mut hits = Vec::new();
    for axis in order {
        let distance = delta[axis];
        if distance == 0. && (axis != order[0] || delta != [0.; 3]) {
            continue;
        }
        let path = body.swept_axis(axis, distance);
        for pos in path.inflated(-BODY_INSET, -BODY_INSET).cells() {
            if let Some((height, hit)) = sample(pos, path) {
                hits.push((body.entry_distance(pos, axis, distance, height), hit));
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        for group in hits.chunk_by(|a, b| a.0 == b.0) {
            step(group);
        }
        hits.clear();
        body = body.offset(axis, distance);
    }
}

/// A cell can overlap several axes and appear in several packets in one tick.
/// Remember its first contact. Simultaneous effects share one collector step.
#[derive(Debug, Default, Clone)]
pub(super) struct Travel {
    seen: Vec<BlockPos>,
    steps: Vec<Touches>,
}

impl Travel {
    fn first(seen: &mut Vec<BlockPos>, pos: BlockPos, hit: Touches) -> bool {
        if hit == Touches::default() || seen.contains(&pos) {
            return false;
        }
        seen.push(pos);
        true
    }

    /// Only accepted displacement contributes contacts. Return water contact
    /// for this particular move, independently of this tick's earlier moves.
    pub fn sweep(
        &mut self,
        blocks: &PublishedBlocks<'_>,
        body: Aabb,
        step: &collision::Motion,
    ) -> bool {
        if step.delta == [0.; 3] {
            return false;
        }
        let moving = Touches::moving_in_bush(step.delta);
        let mut wet = false;
        walk_contacts(
            body,
            step.delta,
            step.order,
            |pos, path| {
                let state = blocks.loaded_block(pos)?;
                let cell = collision::cell(blocks.version(), state).expect("published state");
                let mut hit = Touches::default();
                hit.block(cell.hazard, moving);
                let mut height = 1.;
                if cell.fluid {
                    let fluid = fluid_at(blocks, pos, state);
                    if touches_fluid(path, pos, fluid.height) {
                        hit.fluid(fluid.kind);
                        height = fluid.height;
                        wet |= hit.water;
                    }
                }
                Self::first(&mut self.seen, pos, hit).then_some((height, hit))
            },
            |group| {
                let mut effects = Touches::default();
                for &(_, hit) in group {
                    effects.include(hit);
                }
                self.steps.push(effects);
            },
        );
        wet
    }

    pub fn finish(&mut self, ctx: &PlayerContext, blocks: &PublishedBlocks<'_>) -> Option<Contact> {
        let mut end = Touches::default();
        let here = ctx.sample(blocks, |pos, hit| {
            if Self::first(&mut self.seen, pos, hit) {
                end.include(hit);
            }
        })?;
        if end != Touches::default() {
            self.steps.push(end);
        }
        Some(here)
    }

    pub fn steps(&self) -> &[Touches] {
        &self.steps
    }
}

fn fluid_at(blocks: &PublishedBlocks<'_>, pos: BlockPos, state: u32) -> Surface {
    let above = blocks
        .loaded_block(pos + BlockPos::new(0, 1, 0))
        .unwrap_or(bcore_registry::block_state::AIR);
    surface(blocks.version(), state, above).expect("published fluid")
}

fn touches_fluid(body: Aabb, pos: BlockPos, height: f32) -> bool {
    let inner = body.inflated(-FLUID_INSET, -FLUID_INSET);
    inner.intersects_cell(pos) && inner.bottom() <= f64::from(pos.y) + f64::from(height)
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Contact {
    pub body: Touches,
    pub submerged: bool,
    pub bubbles: bool,
    pub wall: bool,
    pub magma: bool,
}

impl PlayerContext {
    pub(super) fn contact(&self, blocks: &PublishedBlocks<'_>) -> Option<Contact> {
        self.sample(blocks, |_, _| {})
    }

    /// Resolve the body and eye predicates separately. No block read may load a
    /// missing column or substitute air for an undelivered part of the player.
    fn sample(
        &self,
        blocks: &PublishedBlocks<'_>,
        mut visit: impl FnMut(BlockPos, Touches),
    ) -> Option<Contact> {
        let [x, y, z] = self.position;
        let eye = y + self.eye_height();
        let width = f64::from(bindings::player_bounds().width as f32 * 0.8f32);
        let eyes = Aabb::at([x, eye - 5.0e-7, z], width, 1.0e-6);
        let fx = x.floor() as i32;
        let fz = z.floor() as i32;
        let body = self.body();
        let mut here = Contact::default();
        for pos in body.inflated(-BODY_INSET, -BODY_INSET).cells() {
            if !self.has_chunk(pos) {
                return None;
            }
            if !(MIN_Y..=MAX_Y).contains(&pos.y) {
                continue;
            }
            let state = blocks.loaded_block(pos)?;
            let cell = collision::cell(blocks.version(), state)?;
            let mut hit = Touches::default();
            hit.block(cell.hazard, false);
            here.wall |= cell.suffocates(pos, eyes);
            if cell.fluid {
                let fluid = fluid_at(blocks, pos, state);
                if touches_fluid(body, pos, fluid.height) {
                    hit.fluid(fluid.kind);
                    let bottom = f64::from(pos.y);
                    if fluid.kind == Fluid::Water
                        && pos.x == fx
                        && pos.z == fz
                        && (bottom..=bottom + f64::from(fluid.eye_height)).contains(&eye)
                    {
                        here.submerged = true;
                        here.bubbles = cell.hazard == Hazard::Bubbles;
                    }
                }
            }
            here.body.include(hit);
            visit(pos, hit);
        }
        if self.grounded {
            let below = BlockPos::new(fx, (y - BODY_INSET).floor() as i32, fz);
            here.magma = blocks
                .loaded_block(below)
                .and_then(|id| collision::cell(blocks.version(), id))
                .is_some_and(|cell| cell.hazard == Hazard::Magma);
        }
        Some(here)
    }
}

#[cfg(test)]
mod tests;
