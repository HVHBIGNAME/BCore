use std::collections::BTreeMap;

use super::food::Vitals;
use super::{wire, Damage, GameMode, Life, PlayerHandle};

mod persistence;

/// Only effects with a server-side implementation may be granted. The numeric
/// values are checked against both MOB_EFFECT registries in the fixture tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i32)]
pub enum Status {
    InstantHealth = 5,
    InstantDamage = 6,
    Regeneration = 9,
    Resistance = 10,
    FireResistance = 11,
    WaterBreathing = 12,
    Hunger = 16,
    Poison = 18,
    Wither = 19,
    Saturation = 22,
    SlowFalling = 27,
    BreathOfTheNautilus = 39,
}

impl Status {
    pub(super) const ALL: [Self; 12] = [
        Self::InstantHealth,
        Self::InstantDamage,
        Self::Regeneration,
        Self::Resistance,
        Self::FireResistance,
        Self::WaterBreathing,
        Self::Hunger,
        Self::Poison,
        Self::Wither,
        Self::Saturation,
        Self::SlowFalling,
        Self::BreathOfTheNautilus,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "instant_health" => Some(Self::InstantHealth),
            "instant_damage" => Some(Self::InstantDamage),
            "regeneration" => Some(Self::Regeneration),
            "resistance" => Some(Self::Resistance),
            "fire_resistance" => Some(Self::FireResistance),
            "water_breathing" => Some(Self::WaterBreathing),
            "hunger" => Some(Self::Hunger),
            "poison" => Some(Self::Poison),
            "wither" => Some(Self::Wither),
            "saturation" => Some(Self::Saturation),
            "slow_falling" => Some(Self::SlowFalling),
            "breath_of_the_nautilus" => Some(Self::BreathOfTheNautilus),
            _ => None,
        }
    }

    pub fn instant(self) -> bool {
        matches!(
            self,
            Self::InstantHealth | Self::InstantDamage | Self::Saturation
        )
    }

    pub(super) fn due(self, ticks: u64, amp: u8) -> bool {
        let base: u32 = match self {
            Self::Regeneration => 50,
            Self::Poison => 25,
            Self::Wither => 40,
            Self::Resistance
            | Self::SlowFalling
            | Self::FireResistance
            | Self::WaterBreathing
            | Self::BreathOfTheNautilus => return false,
            _ => return true,
        };
        let period = base.wrapping_shr(u32::from(amp));
        period == 0 || ticks % u64::from(period) == 0
    }

    pub(super) fn apply(
        self,
        amp: u8,
        vitals: &mut Vitals,
        mode: GameMode,
    ) -> Option<(Damage, f32)> {
        let shift = u32::from(amp);
        match self {
            Self::InstantHealth => vitals.heal(4i32.wrapping_shl(shift).max(0) as f32),
            Self::InstantDamage => return Some((Damage::Magic, 6i32.wrapping_shl(shift) as f32)),
            Self::Regeneration => vitals.heal(1.),
            Self::Hunger if mode.takes_damage() => vitals.exhaust(0.005 * (f32::from(amp) + 1.)),
            Self::Poison if vitals.health > 1. => return Some((Damage::Magic, 1.)),
            Self::Wither => return Some((Damage::Wither, 1.)),
            Self::Saturation => vitals.eat(i32::from(amp) + 1, (f32::from(amp) + 1.) * 2.),
            _ => {}
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Instance {
    amplifier: u8,
    ticks: i32,
    visible: bool,
}

impl Instance {
    fn packet(self, kind: Status, first: bool) -> Vec<u8> {
        wire::effect(kind as i32, self.amplifier, self.ticks, self.visible, first)
    }

    fn longer_than(self, other: Self) -> bool {
        other.ticks != -1 && (self.ticks == -1 || self.ticks > other.ticks)
    }
}

/// Strongest effect first. A weaker, longer effect continues to count down
/// while it is hidden; at most one entry per amplifier can remain.
#[derive(Default, Debug, Clone)]
pub(super) struct Effects(BTreeMap<Status, Vec<Instance>>);

impl Effects {
    pub fn amplifier(&self, kind: Status) -> Option<u8> {
        Some(self.0.get(&kind)?.first()?.amplifier)
    }

    pub fn give(
        &mut self,
        player: &PlayerHandle,
        kind: Status,
        ticks: i32,
        amplifier: u8,
        visible: bool,
    ) -> bool {
        let stack = self.0.entry(kind).or_default();
        let previous = stack.first().copied();
        let next = Instance {
            amplifier,
            ticks,
            visible,
        };
        let index = stack.partition_point(|s| s.amplifier > amplifier);
        let stronger = index > 0 && !next.longer_than(stack[index - 1]);
        let mut changed = false;
        if !stronger {
            if let Some(old) = stack.get_mut(index).filter(|s| s.amplifier == amplifier) {
                if next.longer_than(*old) {
                    *old = next;
                    changed = true;
                }
            } else {
                stack.insert(index, next);
                changed = true;
            }
            if changed {
                let keep_from = stack[index + 1..].partition_point(|s| !s.longer_than(next));
                stack.drain(index + 1..index + 1 + keep_from);
            }
        }
        stack[0].visible = visible;
        if Some(stack[0]) != previous {
            player
                .outbox
                .push(&stack[0].packet(kind, previous.is_none()));
            changed = true;
        }
        changed
    }

    pub fn clear(&mut self, player: &PlayerHandle, kind: Option<Status>) -> usize {
        let before = self.0.len();
        self.0.retain(|&status, _| {
            if kind.is_some_and(|k| k != status) {
                return true;
            }
            player.outbox.push(&wire::remove_effect(status as i32));
            false
        });
        before - self.0.len()
    }
}

impl Life {
    pub(in crate::blocks) fn slow_falling(&self) -> bool {
        self.effects.amplifier(Status::SlowFalling).is_some()
    }

    pub(super) fn tick_effects(&mut self, mode: GameMode, player: &PlayerHandle) {
        if self.effects.0.is_empty() {
            return;
        }
        for status in Status::ALL {
            let Some(&current) = self.effects.0.get(&status).and_then(|s| s.first()) else {
                continue;
            };
            let time = if current.ticks == -1 {
                self.age
            } else {
                current.ticks as u64
            };
            if self.alive() && status.due(time, current.amplifier) {
                if let Some((kind, amount)) =
                    status.apply(current.amplifier, &mut self.vitals, mode)
                {
                    self.hurt(mode, kind, amount, player);
                }
            }
            let stack = self.effects.0.get_mut(&status).expect("active effect");
            for effect in stack.iter_mut() {
                if effect.ticks > 0 {
                    effect.ticks -= 1;
                }
            }
            if stack[0].ticks == 0 {
                stack.remove(0);
                if stack.is_empty() {
                    self.effects.0.remove(&status);
                    player.outbox.push(&wire::remove_effect(status as i32));
                    continue;
                }
                player.outbox.push(&stack[0].packet(status, false));
            }
        }
    }
}
