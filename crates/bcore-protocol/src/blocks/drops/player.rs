//! Directed drops and death scatter share the player's random source, in action order.
use super::{
    motion, Drop, Drops, GameMode, Inventory, ItemStack, LegacyRandom, PlayerContext, PlayerHandle,
    Position, PublishedBlocks, ServerState, VOID_Y,
};
use bcore_worldgen::loot::LootRng;
use bcore_worldgen::mth::{cos_f32, sin_f32};

/// The native TickThrottler subtracts one per tick, even while no packets
/// arrive. Account for elapsed game ticks only when the next drop arrives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::blocks) struct CreativeDrops {
    last_tick: i64,
    count: u16,
}

impl CreativeDrops {
    pub(in crate::blocks) fn admit(&mut self, now: i64) -> bool {
        let elapsed = now
            .saturating_sub(self.last_tick)
            .clamp(0, i64::from(self.count));
        self.count -= elapsed as u16;
        self.last_tick = now;
        if self.count >= 1480 {
            return false;
        }
        self.count += 20;
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cause {
    Throw,
    Overflow,
    Death,
}

fn position(ctx: &PlayerContext) -> Position {
    let [x, y, z] = ctx.position;
    Position {
        x,
        y: y + ctx.eye_height() - f64::from(0.3f32),
        z,
    }
}

fn velocity(random: &mut LegacyRandom, [yaw, pitch]: [f32; 2], cause: Cause) -> [f64; 3] {
    if cause == Cause::Death {
        let speed = random.next_float() * 0.5;
        let angle = random.next_float() * std::f32::consts::TAU;
        return [-sin_f32(angle) * speed, 0.2, cos_f32(angle) * speed].map(f64::from);
    }
    // Mth uses a lookup table for the player's look vector. The perturbation
    // uses double precision Math.cos/sin after the two float draws.
    let pitch = pitch.to_radians();
    let yaw = yaw.to_radians();
    let angle = f64::from(random.next_float() * std::f32::consts::TAU);
    let speed = f64::from(0.02 * random.next_float());
    let vertical = (random.next_float() - random.next_float()) * 0.1;
    [
        f64::from(-sin_f32(yaw) * cos_f32(pitch) * 0.3) + angle.cos() * speed,
        f64::from(-sin_f32(pitch) * 0.3 + 0.1 + vertical),
        f64::from(cos_f32(yaw) * cos_f32(pitch) * 0.3) + angle.sin() * speed,
    ]
}

impl Drops {
    fn player_drop(
        &mut self,
        player: &PlayerHandle,
        ctx: &mut PlayerContext,
        stack: ItemStack,
        cause: Cause,
    ) -> bool {
        let mut start = position(ctx);
        if start.y < VOID_Y || stack.is_empty() {
            return true;
        }
        if !self.has_room() {
            return false;
        }
        start.y = start.y.min(20_000_000.);
        let uuid = player.offline_uuid();
        let random = ctx.drop_random.get_or_insert_with(|| {
            // BCore starts a separate deterministic sequence for each offline profile.
            let key = u128::from_be_bytes(uuid);
            LegacyRandom::new(self.world_seed ^ key as i64 ^ (key >> 64) as i64 ^ 0x5448524f57)
        });
        let mut item = Drop::new(start, velocity(random, ctx.rotation, cause), stack, 40);
        if cause == Cause::Throw {
            item.thrower = Some(uuid);
        }
        self.add(item);
        true
    }

    pub(in crate::blocks) fn can_throw(
        &self,
        ctx: &PlayerContext,
        updates: &PublishedBlocks<'_>,
    ) -> bool {
        let pos = motion::cell(position(ctx));
        ctx.ready()
            && ctx.game_mode != GameMode::Spectator
            && self.has_room()
            && crate::blocks::in_world(pos)
            && ctx.has_chunk(pos)
            && updates.loaded_block(pos).is_some()
    }

    /// Only an explicit close throws the excess. The cursor keeps anything we cannot publish.
    pub(in crate::blocks) fn drop_remainder(
        &mut self,
        inv: &mut Inventory,
        player: &PlayerHandle,
        ctx: &mut PlayerContext,
        server: &ServerState,
    ) {
        if self.can_throw(ctx, &server.world().blocks()) {
            if let Some(stack) = inv.take_cursor() {
                assert!(self.player_drop(player, ctx, stack, Cause::Overflow));
            }
        }
    }

    pub(in crate::blocks) fn throw(
        &mut self,
        player: &PlayerHandle,
        ctx: &mut PlayerContext,
        stack: ItemStack,
    ) {
        assert!(
            self.player_drop(player, ctx, stack, Cause::Throw),
            "reserve capacity before taking a player stack"
        );
    }

    pub(in crate::blocks) fn on_death(
        &mut self,
        player: &PlayerHandle,
        ctx: &mut PlayerContext,
        stack: ItemStack,
    ) -> bool {
        self.player_drop(player, ctx, stack, Cause::Death)
    }
}

#[cfg(test)]
mod tests;
