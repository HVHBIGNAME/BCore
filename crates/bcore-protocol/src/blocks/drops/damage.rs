//! Base-tick burning precedes movement. Cactus hurts while visiting cells;
//! ignition, lava damage and extinguishing run later in collector order.
use bcore_worldgen::loot::{ItemStack, LegacyRandom, LootRng};

use super::{collision, motion, BlockPos, Drop, PlayerContext, PlayerHandle, Position};
use crate::blocks::contact::{fluid_contact, walk_contacts, Fluid, Hazard};
use crate::blocks::packets;
use crate::chunk::{MAX_Y, MIN_Y};
use crate::chunk_store::ChunkStoreVersion;

pub(super) const MAX_HEALTH: i16 = 5;
pub(super) const LAVA_TICKS: i16 = 300;
pub(super) const FREEZE_LIMIT: u8 = 140;
const FIRE_TICKS: i16 = 160;
const FIRE: &str = "#minecraft:is_fire";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Condition {
    pub health: i16,
    pub fire: i16,
    pub frozen: u8,
}

impl Default for Condition {
    fn default() -> Self {
        Self {
            health: MAX_HEALTH,
            fire: 0,
            frozen: 0,
        }
    }
}

fn resistant(stack: &ItemStack, tag: &str) -> bool {
    stack
        .component("minecraft:damage_resistant")
        .and_then(|value| value.get("types"))
        .and_then(|types| types.as_str())
        == Some(tag)
}

#[derive(Clone, Copy, Debug)]
enum Contact {
    Fire(u8),
    Lava,
    Cactus,
    Water,
    Snow,
}

/// Each touched fire or lava block schedules its own damage callback. Ignition
/// and extinguishing each run once per step, even on a block boundary.
#[derive(Default)]
struct Step {
    fire: Vec<u8>,
    lava: u8,
    snow: bool,
    water: bool,
}

#[derive(Default)]
struct Contacts {
    steps: Vec<Step>,
    cacti: usize,
    snow: bool,
}

impl Contacts {
    fn collect(&mut self, group: &[(f64, Contact)]) {
        let mut step = Step::default();
        for &(_, contact) in group {
            match contact {
                Contact::Fire(points) => step.fire.push(points),
                Contact::Lava => step.lava += 1,
                Contact::Cactus => self.cacti += 1,
                Contact::Water => step.water = true,
                Contact::Snow => step.snow = true,
            }
        }
        self.snow |= step.snow;
        self.steps.push(step);
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Sounds {
    burns: u8,
    extinguish: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Path {
    pub start: Position,
    pub order: [usize; 3],
}

impl Path {
    fn contacts(
        self,
        end: Position,
        version: ChunkStoreVersion,
        block: impl Fn(BlockPos) -> Option<u32>,
    ) -> Contacts {
        let Position { x, y, z } = self.start;
        let body = Drop::bounds(self.start);
        let mut seen = Vec::new();
        let mut contacts = Contacts::default();
        walk_contacts(
            body,
            [end.x - x, end.y - y, end.z - z],
            self.order,
            |pos, path| {
                if !(MIN_Y..=MAX_Y).contains(&pos.y) || seen.contains(&pos) {
                    return None;
                }
                let state = block(pos)?;
                let cell = collision::cell(version, state)?;
                let hit = match cell.hazard {
                    Hazard::Fire(points) => (1., Contact::Fire(points)),
                    Hazard::Cactus => (1., Contact::Cactus),
                    Hazard::Snow => (1., Contact::Snow),
                    _ if cell.fluid => {
                        let above = if pos.y == MAX_Y {
                            bcore_registry::block_state::AIR
                        } else {
                            block(pos + BlockPos::new(0, 1, 0))?
                        };
                        let (kind, height) = fluid_contact(version, path, pos, state, above)?;
                        (
                            height,
                            match kind {
                                Fluid::Water => Contact::Water,
                                Fluid::Lava => Contact::Lava,
                            },
                        )
                    }
                    _ => return None,
                };
                seen.push(pos);
                Some(hit)
            },
            |hits| contacts.collect(hits),
        );
        contacts
    }
}

impl Drop {
    fn hurt(&mut self, tag: Option<&str>, points: i16) -> bool {
        if self.condition.health <= 0 || tag.is_some_and(|tag| resistant(&self.stack, tag)) {
            return false;
        }
        self.condition.health -= points;
        true
    }

    pub(super) fn base_tick(&mut self, in_lava: bool) {
        self.sounds = Sounds::default();
        let lava = in_lava && !self.first_tick;
        self.first_tick = false;
        if self.condition.fire > 0 {
            if resistant(&self.stack, FIRE) {
                self.condition.fire = 0;
            } else {
                if self.condition.fire % 20 == 0 && !lava {
                    self.hurt(Some(FIRE), 1);
                }
                self.condition.fire -= 1;
            }
        }
        if lava {
            self.fall *= 0.5;
        }
        // The shared client flag is sampled before inside-block callbacks.
        self.burning = self.condition.fire > 0;
    }

    fn effects(&mut self, contacts: Contacts) {
        let was_hot = self.condition.fire > 0;
        let was_cold = self.condition.frozen > 0;
        if contacts.snow {
            self.snow_drag = true;
            self.fall = 0.;
        }
        for _ in 0..contacts.cacti {
            if !self.hurt(None, 1) {
                break;
            }
        }
        for step in contacts.steps {
            if self.condition.health <= 0 {
                break;
            }
            if step.snow {
                self.condition.frozen = (self.condition.frozen + 1).min(FREEZE_LIMIT);
            }
            if !step.fire.is_empty() || step.lava > 0 {
                self.condition.frozen = 0;
                if !resistant(&self.stack, FIRE) {
                    self.heat(step.fire, step.lava);
                }
            }
            if self.condition.health > 0 && (step.water || step.snow) {
                self.condition.fire = 0;
            }
        }
        self.sounds.extinguish =
            (was_hot && self.condition.fire == 0) || (was_cold && self.condition.frozen == 0);
    }

    fn heat(&mut self, fire: Vec<u8>, lava: u8) {
        if !fire.is_empty() {
            self.condition.fire = self.condition.fire.max(FIRE_TICKS);
            for points in fire {
                self.hurt(Some(FIRE), points.into());
                if self.condition.health <= 0 {
                    return;
                }
            }
        }
        for _ in 0..lava {
            self.condition.fire = self.condition.fire.max(LAVA_TICKS);
            self.hurt(Some(FIRE), 4);
            if self.condition.health <= 0 || self.ticks.is_multiple_of(10) {
                self.sounds.burns += 1;
            }
            if self.condition.health <= 0 {
                return;
            }
        }
    }

    pub(super) fn check_contacts(
        &mut self,
        version: ChunkStoreVersion,
        block: impl Fn(BlockPos) -> Option<u32>,
    ) {
        // Skipped movement rechecks the last executed path against today's blocks.
        if let Some(path) = self.last_move.filter(|_| self.condition.health > 0) {
            let contacts = path.contacts(self.entity.position, version, block);
            self.effects(contacts);
        }
    }

    pub(super) fn play_sounds(&mut self, players: &[(PlayerHandle, PlayerContext)]) {
        if self.sounds.burns == 0 && !self.sounds.extinguish {
            return;
        }
        let pos = self.entity.position;
        let center = [pos.x, pos.y, pos.z];
        let mut play = |sound: Sound| {
            let pitch = sound.pitch(&mut self.sound_random);
            let frame = sound.packet(center, pitch, self.sound_random.next_long());
            for (player, ctx) in players {
                if !player.is_kicked() && ctx.hears(center, std::iter::once(motion::cell(pos))) {
                    player.outbox.push(&frame);
                }
            }
        };
        for _ in 0..self.sounds.burns {
            play(Sound::Burn);
        }
        if self.sounds.extinguish {
            play(Sound::Extinguish);
        }
    }
}

#[derive(Clone, Copy)]
enum Sound {
    Burn,
    Extinguish,
}

impl Sound {
    fn pitch(self, random: &mut LegacyRandom) -> f32 {
        match self {
            Self::Burn => 2. + random.next_float() * 0.4,
            Self::Extinguish => 1.6 + (random.next_float() - random.next_float()) * 0.4,
        }
    }

    fn packet(self, center: [f64; 3], pitch: f32, seed: i64) -> Vec<u8> {
        let (holder, volume) = match self {
            Self::Burn => (696, 0.4),
            Self::Extinguish => (701, 0.7),
        };
        packets::sound(center, holder, 8, volume, pitch, seed) // AMBIENT
    }
}

#[cfg(test)]
mod tests;
