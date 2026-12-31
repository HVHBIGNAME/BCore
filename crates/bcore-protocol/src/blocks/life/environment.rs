//! Survival timers are advanced once per tick, regardless of the number of
//! movement reports. Breathing uses the final eye position, including bubbles.
use bcore_worldgen::loot::{LegacyRandom, LootRng};

use super::{wire, Damage, GameMode, Life, PlayerContext, PlayerHandle, Status};
use crate::blocks::contact::{Contact, Touches};
use crate::world_state::PublishedBlocks;

const MAX_AIR: i32 = 300;
const FREEZE_LIMIT: u8 = 140;
const FIRE_IMMUNITY: i32 = 20;

#[derive(Debug, Clone, Copy)]
pub(super) struct Exposure {
    pub air: i32,
    pub fire: i32,
    pub frozen: u8,
    flags: u8,
}

impl Default for Exposure {
    fn default() -> Self {
        Self {
            air: MAX_AIR,
            fire: -FIRE_IMMUNITY,
            frozen: 0,
            flags: 0,
        }
    }
}

impl Exposure {
    pub(super) fn restored(air: i32, fire: i32, frozen: u8) -> Self {
        Self {
            air,
            fire,
            frozen,
            flags: u8::from(fire > 0),
        }
    }

    pub(super) fn join_frames(&self, out: &mut Vec<u8>) {
        if self.air != MAX_AIR {
            out.extend(wire::air(self.air));
        }
        if self.flags != 0 {
            out.extend(wire::flags(self.flags));
        }
        if self.frozen != 0 {
            out.extend(wire::frozen(self.frozen));
        }
    }

    fn breathe(&mut self, submerged: bool, hold: bool) -> bool {
        if !submerged {
            self.air = (self.air + 4).min(MAX_AIR);
        } else if !hold {
            self.air -= 1;
            if self.air <= -20 {
                self.air = 0;
                return true;
            }
        }
        false
    }

    fn ignite(&mut self, random: &mut LegacyRandom) {
        let increment = if self.fire < 0 {
            1
        } else {
            1 + random.next_int(2)
        };
        self.fire = self.fire.saturating_add(increment);
        if self.fire >= 0 {
            self.fire = self.fire.max(160);
        }
    }

    fn lava_ignite(&mut self) {
        self.fire = self.fire.max(300);
    }

    // The collector orders simultaneous effects, including extinguishing last.
    // A later step can ignite the player again within the same tick.
    fn apply_step(&mut self, hit: Touches, random: &mut LegacyRandom) {
        if hit.snow {
            self.frozen = (self.frozen + 1).min(FREEZE_LIMIT);
        }
        if hit.fire > 0 || hit.lava {
            self.frozen = 0;
        }
        if hit.fire > 0 {
            self.ignite(random);
        }
        if hit.lava {
            self.lava_ignite();
        }
        if (hit.water || hit.snow) && self.fire > 0 {
            self.fire = 0;
        }
    }

    fn temperatures(&mut self, steps: &[Touches], mode: GameMode, random: &mut LegacyRandom) {
        if self.fire > 0 {
            self.fire -= 1;
        }
        for &step in steps {
            self.apply_step(step, random);
        }
        if !steps.iter().any(|step| step.snow) {
            self.frozen = self.frozen.saturating_sub(2);
        }
        if self.fire <= 0 && !steps.iter().any(|step| step.fire > 0) {
            self.fire = -FIRE_IMMUNITY;
        } else if !mode.takes_damage() {
            self.fire = self.fire.min(1);
        }
    }

    fn sync(&self, previous: Self, player: &PlayerHandle) {
        if self.flags != previous.flags {
            player.outbox.push(&wire::flags(self.flags));
        }
        if self.air != previous.air {
            player.outbox.push(&wire::air(self.air));
        }
        if self.frozen != previous.frozen {
            player.outbox.push(&wire::frozen(self.frozen));
        }
    }

    pub(super) fn clear_on_death(&mut self, player: &PlayerHandle) {
        let previous = *self;
        self.fire = self.fire.min(0);
        self.frozen = 0;
        self.flags = 0;
        self.sync(previous, player);
    }
}

impl Life {
    fn step_on_magma(&mut self, mode: GameMode, player: &PlayerHandle, shift: bool) {
        if !shift {
            self.hurt(mode, Damage::HotFloor, 1., player);
        }
    }

    fn breathe(&mut self, here: Contact, mode: GameMode, player: &PlayerHandle) {
        let refill = self.effects.amplifier(Status::WaterBreathing).is_some();
        let hold = self
            .effects
            .amplifier(Status::BreathOfTheNautilus)
            .is_some();
        let underwater =
            here.submerged && !here.bubbles && !refill && (mode.takes_damage() || hold);
        if self.environment.breathe(underwater, hold) {
            player.outbox.push(&wire::entity_event(67));
            self.hurt(mode, Damage::Drown, 2., player);
        }
    }

    fn contact_damage(&mut self, mode: GameMode, player: &PlayerHandle, hit: Touches) {
        if hit.cactus {
            self.hurt(mode, Damage::Cactus, 1., player);
        }
        if hit.berries {
            self.hurt(mode, Damage::SweetBerryBush, 1., player);
        }
        if hit.campfire != 0 {
            self.hurt(mode, Damage::Campfire, f32::from(hit.campfire), player);
        }
        if hit.fire != 0 {
            self.hurt(mode, Damage::InFire, f32::from(hit.fire), player);
        }
        if hit.lava {
            self.hurt(mode, Damage::Lava, 4., player);
        }
    }

    fn freeze_damage(&mut self, mode: GameMode, player: &PlayerHandle) {
        if self.environment.frozen == FREEZE_LIMIT && self.age.wrapping_add(1) % 40 == 0 {
            self.hurt(mode, Damage::Freeze, 1., player);
        }
    }
}

impl PlayerContext {
    pub(super) fn tick_environment(
        &mut self,
        blocks: &PublishedBlocks<'_>,
        player: &PlayerHandle,
        random: &mut LegacyRandom,
    ) {
        let mut path = std::mem::take(&mut self.motion.travel);
        let Some(here) = path.finish(self, blocks) else {
            return;
        };
        let mode = self.game_mode;
        let previous = self.life.environment;
        let steps = if mode == GameMode::Spectator {
            &[]
        } else {
            path.steps()
        };
        if previous.fire > 0 && previous.fire % 20 == 0 && !here.body.lava && !here.body.water {
            self.life.hurt(mode, Damage::OnFire, 1., player);
        }
        if here.body.lava {
            self.motion.in_lava();
        }
        if here.wall {
            self.life.hurt(mode, Damage::InWall, 1., player);
        }
        if self.life.alive() {
            self.life.breathe(here, mode, player);
        }
        if here.magma {
            self.life.step_on_magma(mode, player, self.motion.shift);
        }
        if !self.life.alive() {
            self.life.environment.sync(previous, player);
            return;
        }
        let env = &mut self.life.environment;
        env.temperatures(steps, mode, random);
        env.flags = u8::from(env.fire > 0)
            | (u8::from(self.motion.shift) << 1)
            | (u8::from(self.motion.sprinting) << 3);
        env.sync(previous, player);
        for &step in steps {
            self.life.contact_damage(mode, player, step);
        }
        self.life.freeze_damage(mode, player);
    }
}

#[cfg(test)]
mod tests;
