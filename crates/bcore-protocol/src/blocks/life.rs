//! Player state advanced once per game tick. Numeric inputs and packet bodies
//! are checked against the paired Java observations in survival_26_3.json.
mod commands;
mod effects;
mod environment;
mod experience;
mod food;
mod persistence;
mod wire;

use super::{movement::PlayerMotion, runtime::BlockOwner, PlayerContext};
use crate::game_rules::Rule;
use crate::gameplay::{encode_abilities_for, encode_game_state_change, Difficulty, GameMode};
use crate::shared::{PlayerHandle, ServerState};

use effects::Effects;
pub use effects::Status;
use experience::Experience;
pub(super) use food::food;
use food::{Eating, Vitals};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Damage {
    Cactus,
    Campfire,
    Drown,
    Fall,
    Freeze,
    HotFloor,
    InFire,
    InWall,
    Lava,
    OnFire,
    SweetBerryBush,
    Magic,
    Wither,
    Starve,
    Void,
    Kill,
}

impl Damage {
    fn enabled(self, player: &PlayerHandle) -> bool {
        let guard = match self {
            Self::Fall => Rule::FallDamage,
            Self::Drown => Rule::DrowningDamage,
            Self::Freeze => Rule::FreezeDamage,
            kind if kind.is_fire() => Rule::FireDamage,
            _ => return true,
        };
        player.settings.enabled(guard)
    }

    fn is_fire(self) -> bool {
        matches!(
            self,
            Self::InFire | Self::OnFire | Self::Lava | Self::Campfire | Self::HotFloor
        )
    }

    fn exhaustion(self) -> f32 {
        match self {
            Self::InFire
            | Self::Lava
            | Self::Campfire
            | Self::HotFloor
            | Self::Cactus
            | Self::SweetBerryBush => 0.1,
            _ => 0.,
        }
    }

    fn message(self, player: &str) -> String {
        let reason = match self {
            Self::Cactus => "was pricked to death",
            Self::Drown => "drowned",
            Self::Fall => "hit the ground too hard",
            Self::Freeze => "froze to death",
            Self::HotFloor => "discovered the floor was lava",
            Self::Campfire | Self::InFire => "went up in flames",
            Self::InWall => "suffocated in a wall",
            Self::Lava => "tried to swim in lava",
            Self::OnFire => "burned to death",
            Self::SweetBerryBush => "was poked to death by a sweet berry bush",
            Self::Magic => "was killed by magic",
            Self::Wither => "withered away",
            Self::Starve => "starved to death",
            Self::Void => "fell out of the world",
            Self::Kill => "was killed",
        };
        format!("{player} {reason}")
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct Life {
    vitals: Vitals,
    xp: Experience,
    effects: Effects,
    environment: environment::Exposure,
    eating: Option<Eating>,
    age: u64,
    cooldown: u8,
    last_hit: f32,
    death: Option<Damage>,
    /// Distinguish a kept inventory from stacks that could not be spawned at
    /// the entity limit. The latter must survive a respawn with the rule off.
    kept_at_death: bool,
}

impl Life {
    pub(crate) fn alive(&self) -> bool {
        self.vitals.health > 0.0
    }

    pub(super) fn can_sprint(&self) -> bool {
        self.vitals.food > 6
    }

    pub(super) fn exhaust(&mut self, amount: f32) {
        self.vitals.exhaust(amount);
    }

    fn tick(&mut self, mode: GameMode, difficulty: Difficulty, player: &PlayerHandle) {
        self.age = self.age.wrapping_add(1);
        self.cooldown = self.cooldown.saturating_sub(1);
        self.tick_effects(mode, player);
        if !self.alive() {
            return;
        }
        let regenerate = player.settings.enabled(Rule::NaturalHealthRegeneration);
        if regenerate && difficulty == Difficulty::Peaceful {
            self.vitals.peaceful(self.age);
        }
        if self.vitals.tick_food(difficulty, regenerate) {
            self.hurt(mode, Damage::Starve, 1., player);
        }
    }

    /// During the first half of the damage cooldown only the excess over the
    /// strongest recent hit applies. Resistance is applied after this comparison.
    pub(super) fn hurt(
        &mut self,
        mode: GameMode,
        kind: Damage,
        amount: f32,
        player: &PlayerHandle,
    ) {
        let bypass = matches!(kind, Damage::Kill | Damage::Void);
        if !self.alive()
            || amount <= 0.
            || (!mode.takes_damage() && !bypass)
            || !kind.enabled(player)
        {
            return;
        }
        if kind.is_fire() && self.effects.amplifier(Status::FireResistance).is_some() {
            return;
        }
        let mut taken = amount;
        if self.cooldown > 10 && kind != Damage::Kill {
            if amount <= self.last_hit {
                return;
            }
            taken -= self.last_hit;
        } else {
            self.cooldown = 20;
            player.outbox.push(&wire::damage(kind));
            player.outbox.push(&wire::hurt());
        }
        self.last_hit = amount;
        if !bypass && kind != Damage::Starve {
            if let Some(amp) = self.effects.amplifier(Status::Resistance) {
                let remaining = (25 - 5 * (i32::from(amp) + 1)).max(0);
                taken = taken * remaining as f32 / 25.;
            }
        }
        if taken > 0. && mode.takes_damage() {
            self.vitals.exhaust(kind.exhaustion());
        }
        self.vitals.health = (self.vitals.health - taken).max(0.);
        if !self.alive() {
            self.death = Some(kind);
        }
    }
}

impl BlockOwner {
    pub(super) fn tick_players(&mut self, server: &ServerState) {
        let difficulty = server.difficulty();
        let blocks = server.world().blocks();
        for player in server.players() {
            let mut context = player.context();
            if !context.player_loaded || !context.life.alive() || player.is_kicked() {
                continue;
            }
            if context.pending_teleport.is_none() {
                context.tick_gravity(&blocks, &player);
            }
            if context.life.alive() {
                context.tick_environment(&blocks, &player, &mut self.fire_random);
            }
            if context.position[1] < f64::from(crate::chunk::MIN_Y - 64) && context.ready() {
                context
                    .life
                    .hurt(context.game_mode, Damage::Void, 4., &player);
            }
            if context.life.alive() {
                self.tick_eating(&player, &mut context);
                context.life.tick(context.game_mode, difficulty, &player);
            }
            self.publish_player(server, &player, context);
        }
    }

    pub(super) fn publish_player(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        mut context: PlayerContext,
    ) {
        self.validate_chest(server, player, &context);
        context.life.vitals.sync(player);
        if let Some(kind) = context.life.death.take() {
            self.cancel_mining(server, player.id);
            context.life.stop_eating(player);
            context.interaction_epoch = context.interaction_epoch.wrapping_add(1);
            context.pending_teleport = None;
            context.life.environment.clear_on_death(player);
            let inventory = self.inventories.entry(player.id).or_default();
            context.life.kept_at_death = server.rule(Rule::KeepInventory);
            if context.game_mode == GameMode::Spectator || context.life.kept_at_death {
                inventory.close();
                inventory.mark_profile_dirty();
            } else {
                inventory.drop_on_death(|stack| self.drops.on_death(player, &mut context, stack));
            }
            context.motion = PlayerMotion::default();
            player.outbox.push(&inventory.content());
            player.outbox.push(&wire::entity_event(3));
            if server.rule(Rule::ShowDeathMessages) {
                let message = kind.message(&player.name);
                player.outbox.push(&wire::death(&message));
                server.broadcast(&crate::chat::encode_system_message(&message));
            } else {
                player.outbox.push(&wire::death(""));
            }
        }
        player.publish_context(context);
    }

    pub(super) fn respawn(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        context: &mut PlayerContext,
    ) {
        if context.life.alive() {
            return;
        }
        let inventory = self.inventories.entry(player.id).or_default();
        let mut frames = wire::respawn(
            crate::join::hashed_seed(server.world().seed()),
            context.game_mode,
            Some(context.position),
        );
        if context.life.environment.air != environment::Exposure::default().air {
            frames.extend(wire::air(environment::Exposure::default().air));
        }
        let mut next = Life::default();
        if context.game_mode == GameMode::Spectator || server.rule(Rule::KeepInventory) {
            next.xp = context.life.xp;
        } else {
            if context.life.kept_at_death {
                inventory.clear(None, u32::MAX);
            }
            inventory.select(0);
        }
        inventory.mark_profile_dirty();
        context.life = next;
        context.player_loaded = false;
        context.rotation = [0.; 2];
        frames.extend(context.teleport(context.spawn));
        frames.extend(encode_game_state_change(13, 0.));
        frames.extend(server.difficulty().packet());
        frames.extend(encode_abilities_for(context.game_mode));
        frames.extend(wire::held(inventory.selected));
        frames.extend(inventory.content());
        frames.extend(context.life.xp.packet());
        frames.extend(crate::gameplay::encode_full_health());
        player.outbox.push(&frames);
        server.send_clock(player.id);
    }
}

#[cfg(test)]
mod tests;
