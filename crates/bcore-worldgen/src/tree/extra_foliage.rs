use super::{
    extra_data::{chance, int_provider, number, with_property},
    fallen::Pos,
    place_leaves_row, try_place_leaf, FoliageAttachment, IntProvider, ShapeSink, TreeConfig,
    TreeRandom,
};
use crate::block_predicate::{kind, FeatureResult};
use crate::feature_world::FeatureError;
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum ExtraFoliage {
    Bush(i32),
    Jungle(i32),
    MegaPine(IntProvider),
    RandomSpread {
        height: IntProvider,
        attempts: i32,
    },
    Cherry {
        height: IntProvider,
        wide_hole: f32,
        corner_hole: f32,
        hanging: f32,
        extension: f32,
    },
    Poplar {
        height: IntProvider,
        side_hole_chance: f32,
    },
}

impl ExtraFoliage {
    pub(super) fn parse(value: &Value) -> FeatureResult<Self> {
        Ok(match kind(value)? {
            "bush_foliage_placer" => Self::Bush(number(&value["height"])?),
            "jungle_foliage_placer" => Self::Jungle(number(&value["height"])?),
            "mega_pine_foliage_placer" => Self::MegaPine(int_provider(&value["crown_height"])?),
            "random_spread_foliage_placer" => Self::RandomSpread {
                height: int_provider(&value["foliage_height"])?,
                attempts: number(&value["leaf_placement_attempts"])?,
            },
            "cherry_foliage_placer" => Self::Cherry {
                height: int_provider(&value["height"])?,
                wide_hole: chance(&value["wide_bottom_layer_hole_chance"])?,
                corner_hole: chance(&value["corner_hole_chance"])?,
                hanging: chance(&value["hanging_leaves_chance"])?,
                extension: chance(&value["hanging_leaves_extension_chance"])?,
            },
            "poplar_foliage_placer" => Self::Poplar {
                height: int_provider(&value["height"])?,
                side_hole_chance: chance(&value["side_hole_chance"])?,
            },
            other => return Err(FeatureError::Unsupported(format!("tree foliage {other}"))),
        })
    }
    pub(super) fn height<R: TreeRandom + ?Sized>(&self, random: &mut R) -> i32 {
        match self {
            Self::Bush(h) | Self::Jungle(h) => *h,
            Self::MegaPine(p)
            | Self::RandomSpread { height: p, .. }
            | Self::Cherry { height: p, .. }
            | Self::Poplar { height: p, .. } => p.sample(random),
        }
    }
    pub(super) fn skip<R: TreeRandom + ?Sized>(
        &self,
        r: &mut R,
        x: i32,
        y: i32,
        z: i32,
        radius: i32,
    ) -> bool {
        match self {
            Self::Bush(_) => x == radius && z == radius && r.next_i32_bounded(2) == 0,
            Self::Jungle(_) | Self::MegaPine(_) => x + z >= 7 || x * x + z * z > radius * radius,
            Self::RandomSpread { .. } | Self::Poplar { .. } => false,
            Self::Cherry {
                wide_hole,
                corner_hole,
                ..
            } => {
                if y == -1 && (x == radius || z == radius) && r.next_f32() < *wide_hole {
                    return true;
                }
                let corner = x == radius && z == radius;
                if radius > 2 {
                    corner || (x + z > radius * 2 - 2 && r.next_f32() < *corner_hole)
                } else {
                    corner && r.next_f32() < *corner_hole
                }
            }
        }
    }
}

pub(super) fn place<P: ShapeSink + ?Sized, R: TreeRandom + ?Sized>(
    kind: &ExtraFoliage,
    world: &mut P,
    r: &mut R,
    config: &TreeConfig,
    a: &FoliageAttachment,
    height: i32,
    radius: i32,
    offset: i32,
) {
    match kind {
        ExtraFoliage::Bush(_) => {
            for y in (offset - height..=offset).rev() {
                place_leaves_row(world, r, config, a, radius + a.radius_offset - 1 - y, y);
            }
        }
        ExtraFoliage::Jungle(_) => {
            let h = if a.double_trunk {
                height
            } else {
                1 + r.next_i32_bounded(2)
            };
            for y in (offset - h..=offset).rev() {
                place_leaves_row(world, r, config, a, radius + a.radius_offset + 1 - y, y);
            }
        }
        ExtraFoliage::MegaPine(_) => {
            let mut previous = 0;
            for y in a.y - height + offset..=a.y + offset {
                let below = a.y - y;
                let smooth = radius
                    + a.radius_offset
                    + (below as f32 / height as f32 * 3.5_f32).floor() as i32;
                let jagged = smooth + i32::from(below > 0 && smooth == previous && y & 1 == 0);
                place_leaves_row(world, r, config, &FoliageAttachment { y, ..*a }, jagged, 0);
                previous = smooth;
            }
        }
        ExtraFoliage::RandomSpread { attempts, .. } => {
            for _ in 0..*attempts {
                if world.failed() {
                    return;
                }
                let x = a.x + r.next_i32_bounded(radius) - r.next_i32_bounded(radius);
                let y = a.y + r.next_i32_bounded(height) - r.next_i32_bounded(height);
                let z = a.z + r.next_i32_bounded(radius) - r.next_i32_bounded(radius);
                try_place_leaf(world, r, config, (x, y, z));
            }
        }
        ExtraFoliage::Cherry {
            hanging, extension, ..
        } => {
            let a = FoliageAttachment {
                y: a.y + offset,
                ..*a
            };
            let size = radius + a.radius_offset - 1;
            place_leaves_row(world, r, config, &a, size - 2, height - 3);
            place_leaves_row(world, r, config, &a, size - 1, height - 4);
            for y in (0..=height - 5).rev() {
                place_leaves_row(world, r, config, &a, size, y);
            }
            hanging_row(world, r, config, &a, size, -1, *hanging, *extension);
            hanging_row(world, r, config, &a, size - 1, -2, *hanging, *extension);
        }
        ExtraFoliage::Poplar {
            side_hole_chance, ..
        } => {
            let base = FoliageAttachment {
                y: a.y + offset,
                ..*a
            };
            let r_radius = radius + a.radius_offset - 1;
            let corner_bool = r.next_bool();
            let double_trunk = base.double_trunk;
            let h = height;
            poplar_row(
                world,
                r,
                config,
                &base,
                r_radius - 2,
                h - 1,
                double_trunk,
                h,
                corner_bool,
                *side_hole_chance,
            );
            poplar_row(
                world,
                r,
                config,
                &base,
                r_radius - 1,
                h - 2,
                double_trunk,
                h,
                corner_bool,
                *side_hole_chance,
            );
            poplar_row(
                world,
                r,
                config,
                &base,
                r_radius - 1,
                h - 3,
                double_trunk,
                h,
                corner_bool,
                *side_hole_chance,
            );
            let mut y = h - 4;
            while y >= 1 {
                poplar_row(
                    world,
                    r,
                    config,
                    &base,
                    r_radius,
                    y,
                    double_trunk,
                    h,
                    corner_bool,
                    *side_hole_chance,
                );
                y -= 1;
            }
            poplar_replace_leaves_with_log(
                world,
                r,
                config,
                &base,
                r_radius,
                h - 4,
                double_trunk,
                h,
                corner_bool,
            );
            poplar_row(
                world,
                r,
                config,
                &base,
                r_radius - 1,
                0,
                double_trunk,
                h,
                corner_bool,
                *side_hole_chance,
            );
            poplar_row(
                world,
                r,
                config,
                &base,
                (r_radius - 2).clamp(1, 2),
                -1,
                double_trunk,
                h,
                corner_bool,
                *side_hole_chance,
            );
        }
    }
}

fn poplar_corner_to_cut(dx: i32, dz: i32, radius: i32, partial: bool, corner_bool: bool) -> i32 {
    let corner = if corner_bool {
        (dx > 0 && dz > 0) || (dx < 0 && dz < 0)
    } else {
        (dx > 0 && dz < 0) || (dz > 0 && dx < 0)
    };
    if corner {
        radius - 1
    } else if partial {
        radius + 1
    } else {
        radius
    }
}

fn poplar_within_rhombus(radius: i32, abs_dx: i32, abs_dz: i32, corner: i32, extra: i32) -> bool {
    abs_dx + abs_dz <= radius * 2 - (corner + extra)
}

#[allow(clippy::too_many_arguments)]
fn poplar_should_skip<R: TreeRandom + ?Sized>(
    r: &mut R,
    dx: i32,
    y: i32,
    dz: i32,
    radius: i32,
    foliage_height: i32,
    corner_bool: bool,
    side_hole_chance: f32,
) -> bool {
    let partial = foliage_height - 1 == y || foliage_height - 2 == y;
    let corner = poplar_corner_to_cut(dx, dz, radius, partial, corner_bool);
    let abs_dx = dx.abs();
    let abs_dz = dz.abs();
    if partial && (abs_dx == radius || abs_dz == radius) {
        return true;
    }
    let side_hole = r.next_f32() <= side_hole_chance;
    !poplar_within_rhombus(radius, abs_dx, abs_dz, corner, i32::from(side_hole))
}

#[allow(clippy::too_many_arguments)]
fn poplar_row<P: ShapeSink + ?Sized, R: TreeRandom + ?Sized>(
    world: &mut P,
    r: &mut R,
    config: &TreeConfig,
    base: &FoliageAttachment,
    radius: i32,
    y: i32,
    double_trunk: bool,
    foliage_height: i32,
    corner_bool: bool,
    side_hole_chance: f32,
) {
    let offset = i32::from(double_trunk);
    for dx in -radius..=radius + offset {
        for dz in -radius..=radius + offset {
            if world.failed() {
                return;
            }
            if poplar_should_skip(
                r,
                dx,
                y,
                dz,
                radius,
                foliage_height,
                corner_bool,
                side_hole_chance,
            ) {
                continue;
            }
            try_place_leaf(world, r, config, (base.x + dx, base.y + y, base.z + dz));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn poplar_replace_leaves_with_log<P: ShapeSink + ?Sized, R: TreeRandom + ?Sized>(
    world: &mut P,
    _r: &mut R,
    config: &TreeConfig,
    base: &FoliageAttachment,
    radius: i32,
    y: i32,
    double_trunk: bool,
    foliage_height: i32,
    corner_bool: bool,
) {
    let offset = i32::from(double_trunk);
    for dx in -radius..=radius + offset {
        for dz in -radius..=radius + offset {
            if world.failed() {
                return;
            }
            let abs_dx = dx.abs();
            let abs_dz = dz.abs();
            let partial = foliage_height - 1 == y || foliage_height - 2 == y;
            let corner = poplar_corner_to_cut(abs_dx, abs_dz, radius, partial, corner_bool);
            if !poplar_within_rhombus(radius, abs_dx, abs_dz, corner, 2) {
                continue;
            }
            let place =
                (abs_dz == 0 && radius - abs_dx >= 4) || (abs_dx == 0 && radius - abs_dz >= 4);
            if !place {
                continue;
            }
            let pos = (base.x + dx, base.y + y, base.z + dz);
            if world.state(pos) != Some(config.leaves) {
                continue;
            }
            let axis = if abs_dz == 0 { "x" } else { "z" };
            let state = with_property(config.log, "axis", axis);
            world.leaf(pos, state);
        }
    }
}

fn hanging_row<P: ShapeSink + ?Sized, R: TreeRandom + ?Sized>(
    world: &mut P,
    r: &mut R,
    config: &TreeConfig,
    a: &FoliageAttachment,
    radius: i32,
    y: i32,
    chance: f32,
    extension: f32,
) {
    place_leaves_row(world, r, config, a, radius, y);
    if world.failed() {
        return;
    }
    let offset = i32::from(a.double_trunk);
    let log = (a.x, a.y - 1, a.z);
    for ((dx, dz), (ex, ez)) in [
        ((0, -1), (1, 0)),
        ((1, 0), (0, 1)),
        ((0, 1), (-1, 0)),
        ((-1, 0), (0, -1)),
    ] {
        let edge = radius + if ex > 0 || ez > 0 { offset } else { 0 };
        let mut p = (
            a.x + ex * edge - dx * radius,
            a.y + y - 1,
            a.z + ez * edge - dz * radius,
        );
        for _ in -radius..radius + offset {
            if world.failed() {
                return;
            }
            if world.leaf_is_set((p.0, p.1 + 1, p.2))
                && try_extension(world, r, config, chance, log, p)
            {
                try_extension(world, r, config, extension, log, (p.0, p.1 - 1, p.2));
            }
            p.0 += dx;
            p.2 += dz;
        }
    }
}

fn try_extension<P: ShapeSink + ?Sized, R: TreeRandom + ?Sized>(
    world: &mut P,
    r: &mut R,
    config: &TreeConfig,
    chance: f32,
    log: Pos,
    pos: Pos,
) -> bool {
    if world.failed() {
        return false;
    }
    if (pos.0 - log.0).abs() + (pos.1 - log.1).abs() + (pos.2 - log.2).abs() >= 7
        || r.next_f32() > chance
    {
        return false;
    }
    try_place_leaf(world, r, config, pos)
}
