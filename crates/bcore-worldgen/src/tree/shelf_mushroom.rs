//! Shared 26.3 `ShelfMushroomDecorator` algorithm for standing and fallen trees.
use super::extra_data::{default_state, with_property};
use super::TreeRandom;
use crate::block_predicate::FeatureResult;
use crate::feature_world::Pos;

#[derive(Clone, Copy)]
struct Horizontal {
    dx: i32,
    dz: i32,
    facing: &'static str,
}

const NORTH: Horizontal = Horizontal {
    dx: 0,
    dz: -1,
    facing: "north",
};
const EAST: Horizontal = Horizontal {
    dx: 1,
    dz: 0,
    facing: "east",
};
const SOUTH: Horizontal = Horizontal {
    dx: 0,
    dz: 1,
    facing: "south",
};
const WEST: Horizontal = Horizontal {
    dx: -1,
    dz: 0,
    facing: "west",
};
/// `Direction.Plane.HORIZONTAL` iteration / random selection order.
const HORIZONTAL: [Horizontal; 4] = [NORTH, EAST, SOUTH, WEST];

pub(crate) trait ShelfMushroomContext {
    fn get_block(&self, pos: Pos) -> u32;
    fn place(&mut self, pos: Pos, state: u32);
}

fn relative(pos: Pos, dir: Horizontal) -> Pos {
    (pos.0 + dir.dx, pos.1, pos.2 + dir.dz)
}

fn offset(pos: Pos, dir: Horizontal) -> Pos {
    relative(pos, dir)
}

fn is_replaceable<C: ShelfMushroomContext + ?Sized>(ctx: &C, pos: Pos) -> FeatureResult<bool> {
    let catalog = crate::block_predicate::catalog();
    let state = ctx.get_block(pos);
    if !catalog.info(state)?.replaceable() {
        return Ok(false);
    }
    if catalog.is_block(state, "minecraft:water")? {
        return Ok(false);
    }
    for dir in HORIZONTAL {
        if catalog.is_block(ctx.get_block(relative(pos, dir)), "minecraft:water")? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn has_shelf_mushroom_at<C: ShelfMushroomContext + ?Sized>(
    ctx: &C,
    pos: Pos,
) -> FeatureResult<bool> {
    crate::block_predicate::catalog().is_block(ctx.get_block(pos), "minecraft:shelf_mushroom")
}

fn has_horizontally_adjacent_shelf_mushroom<C: ShelfMushroomContext + ?Sized>(
    ctx: &C,
    pos: Pos,
) -> FeatureResult<bool> {
    for dir in HORIZONTAL {
        if has_shelf_mushroom_at(ctx, relative(pos, dir))? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn place_mushroom<C: ShelfMushroomContext + ?Sized, R: TreeRandom + ?Sized>(
    ctx: &mut C,
    random: &mut R,
    pos: Pos,
    dir: Horizontal,
) -> FeatureResult<()> {
    let age = random.next_i32_bounded(2).to_string();
    let state = with_property(default_state("minecraft:shelf_mushroom"), "age", &age);
    let state = with_property(state, "facing", dir.facing);
    ctx.place(pos, state);
    Ok(())
}

fn try_place_on_standing_tree<C: ShelfMushroomContext + ?Sized, R: TreeRandom + ?Sized>(
    ctx: &mut C,
    random: &mut R,
    pos: Pos,
    dir: Horizontal,
) -> FeatureResult<bool> {
    let mushroom_pos = offset(pos, dir);
    if !is_replaceable(ctx, mushroom_pos)? {
        return Ok(false);
    }
    if has_shelf_mushroom_at(ctx, (mushroom_pos.0, mushroom_pos.1 - 1, mushroom_pos.2))? {
        return Ok(false);
    }
    place_mushroom(ctx, random, mushroom_pos, dir)?;
    Ok(true)
}

fn try_place_on_fallen_tree<C: ShelfMushroomContext + ?Sized, R: TreeRandom + ?Sized>(
    ctx: &mut C,
    random: &mut R,
    pos: Pos,
    dir: Horizontal,
) -> FeatureResult<()> {
    let mushroom_pos = offset(pos, dir);
    if !is_replaceable(ctx, mushroom_pos)? {
        return Ok(());
    }
    if has_horizontally_adjacent_shelf_mushroom(ctx, mushroom_pos)?
        || has_horizontally_adjacent_shelf_mushroom(ctx, pos)?
    {
        return Ok(());
    }
    place_mushroom(ctx, random, mushroom_pos, dir)?;
    Ok(())
}

fn place_on_standing_tree<C: ShelfMushroomContext + ?Sized, R: TreeRandom + ?Sized>(
    ctx: &mut C,
    random: &mut R,
    logs: &[Pos],
) -> FeatureResult<()> {
    let first = HORIZONTAL[random.next_i32_bounded(4) as usize];
    let second = HORIZONTAL[(HORIZONTAL
        .iter()
        .position(|d| d.facing == first.facing)
        .unwrap()
        + 1)
        % 4];
    let origin_y = logs[0].1;
    for &pos in logs {
        let diff = pos.1 - origin_y;
        if !(1..=4).contains(&diff) {
            continue;
        }
        for dir in [first, second] {
            if random.next_f32() <= 0.25 && try_place_on_standing_tree(ctx, random, pos, dir)? {
                break;
            }
        }
    }
    Ok(())
}

fn place_on_fallen_log<C: ShelfMushroomContext + ?Sized, R: TreeRandom + ?Sized>(
    ctx: &mut C,
    random: &mut R,
    logs: &[Pos],
) -> FeatureResult<()> {
    let first = logs[0];
    let last = logs[logs.len() - 1];
    let directions = if first.0 != last.0 {
        [NORTH, SOUTH]
    } else {
        [EAST, WEST]
    };
    for &pos in logs {
        for dir in directions {
            if random.next_f32() <= 0.25 {
                try_place_on_fallen_tree(ctx, random, pos, dir)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn decorate<C: ShelfMushroomContext + ?Sized, R: TreeRandom + ?Sized>(
    ctx: &mut C,
    random: &mut R,
    logs: &[Pos],
    probability: f32,
) -> FeatureResult<()> {
    // Native proceeds only when nextFloat() < probability.
    if random.next_f32() >= probability {
        return Ok(());
    }
    if logs.is_empty() {
        return Ok(());
    }
    let fallen = logs[0].1 == logs[logs.len() - 1].1;
    if fallen {
        place_on_fallen_log(ctx, random, logs)
    } else {
        place_on_standing_tree(ctx, random, logs)
    }
}
