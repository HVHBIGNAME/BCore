use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

use super::{
    wire, BlockOwner, Difficulty, GameMode, Life, PlayerContext, PlayerHandle, ServerState,
};
use crate::blocks::packets;

#[derive(Debug, Clone, Copy, Deserialize)]
pub(in crate::blocks) struct Food {
    pub(super) nutrition: i32,
    pub(super) saturation: f32,
    pub(super) ticks: u8,
}

pub(in crate::blocks) fn food(item: u32) -> Option<Food> {
    #[derive(Deserialize)]
    struct Rules {
        foods: BTreeMap<String, Food>,
    }
    #[derive(Deserialize)]
    struct Capture {
        rules: Rules,
    }
    static FOODS: OnceLock<BTreeMap<u32, Food>> = OnceLock::new();
    FOODS
        .get_or_init(|| {
            let data: Capture =
                serde_json::from_slice(include_bytes!("../../../data/survival_26_3.json"))
                    .expect("verified food components");
            data.rules
                .foods
                .into_iter()
                .map(|(key, rule)| {
                    let id = bcore_registry::registry_id("ITEM", &key).expect("food registry key");
                    assert!(rule.ticks > 0 && rule.nutrition > 0);
                    (id, rule)
                })
                .collect()
        })
        .get(&item)
        .copied()
}

#[derive(Debug, Clone)]
pub(super) struct Eating {
    epoch: u64,
    hand: u8,
    slot: u8,
    item: u32,
    remaining: u8,
}

#[derive(Debug, Clone)]
pub(super) struct Vitals {
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub timer: u8,
    pub last_sent: (f32, i32, bool),
}

impl Default for Vitals {
    fn default() -> Self {
        Self {
            health: 20.,
            food: 20,
            saturation: 5.,
            exhaustion: 0.,
            timer: 0,
            last_sent: (20., 20, false),
        }
    }
}

impl Vitals {
    pub fn sync(&mut self, player: &PlayerHandle) {
        let current = (self.health, self.food, self.saturation == 0.);
        if current != self.last_sent {
            player.outbox.push(&crate::gameplay::encode_update_health(
                self.health,
                self.food,
                self.saturation,
            ));
            self.last_sent = current;
        }
    }

    pub fn heal(&mut self, amount: f32) {
        if self.health > 0. {
            self.health = (self.health + amount).min(20.);
        }
    }

    pub fn eat(&mut self, nutrition: i32, saturation: f32) {
        self.food = (self.food + nutrition).clamp(0, 20);
        self.saturation = (self.saturation + saturation).clamp(0., self.food as f32);
    }

    pub fn exhaust(&mut self, amount: f32) {
        self.exhaustion = (self.exhaustion + amount).min(40.);
    }

    pub fn peaceful(&mut self, age: u64) {
        if age % 20 == 0 {
            self.heal(1.);
            if self.saturation < 20. {
                self.saturation += 1.;
            }
        }
        if age % 10 == 0 && self.food < 20 {
            self.food += 1;
        }
    }

    /// Advance the shared regeneration/starvation timer. A true result requests
    /// one point of starvation damage, subject to the usual player damage rules.
    pub fn tick_food(&mut self, difficulty: Difficulty, regenerate: bool) -> bool {
        if self.exhaustion > 4. {
            self.exhaustion -= 4.;
            if self.saturation > 0. {
                self.saturation = (self.saturation - 1.).max(0.);
            } else if difficulty != Difficulty::Peaceful {
                self.food = (self.food - 1).max(0);
            }
        }
        let hurt = regenerate && self.health > 0. && self.health < 20.;
        let fast = hurt && self.food == 20 && self.saturation > 0.;
        if self.food != 0 && !(hurt && self.food >= 18) {
            self.timer = 0;
            return false;
        }
        self.timer += 1;
        if self.timer < if fast { 10 } else { 80 } {
            return false;
        }
        self.timer = 0;
        if self.food == 0 {
            return self.health > 10.
                || difficulty == Difficulty::Hard
                || (difficulty == Difficulty::Normal && self.health > 1.);
        }
        let amount = if fast { self.saturation.min(6.) } else { 6. };
        self.heal(amount / 6.);
        self.exhaust(amount);
        false
    }
}

impl Life {
    pub(in crate::blocks) fn stop_eating(&mut self, player: &PlayerHandle) {
        if self.eating.take().is_some() {
            player.outbox.push(&wire::using(None));
        }
    }
}

impl BlockOwner {
    pub(in crate::blocks) fn start_eating(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        context: &mut PlayerContext,
        hand: u8,
    ) {
        if !context.ready()
            || context.game_mode == GameMode::Spectator
            || context.life.eating.is_some()
        {
            return;
        }
        let inventory = self.inventories.entry(player.id).or_default();
        let slot = inventory.hand(hand);
        let Some(stack) = inventory.get(slot) else {
            return;
        };
        let item = stack.gameplay_id();
        let Some(rule) = food(item) else { return };
        if context.life.vitals.food >= 20 && context.game_mode != GameMode::Creative {
            player
                .outbox
                .push(&packets::inventory_slot(slot, Some(stack)));
            return;
        }
        self.cancel_mining(server, player.id);
        context.life.eating = Some(Eating {
            epoch: context.interaction_epoch,
            hand,
            slot,
            item,
            remaining: rule.ticks,
        });
        player.outbox.push(&wire::using(Some(hand)));
    }

    pub(in crate::blocks) fn validate_eating(
        &self,
        player: &PlayerHandle,
        context: &mut PlayerContext,
    ) {
        let Some(use_item) = &context.life.eating else {
            return;
        };
        if !context.ready()
            || context.interaction_epoch != use_item.epoch
            || !self.inventories.get(&player.id).is_some_and(|inv| {
                inv.hand(use_item.hand) == use_item.slot
                    && inv.get(use_item.slot).map(|s| s.gameplay_id()) == Some(use_item.item)
            })
        {
            context.life.stop_eating(player);
        }
    }

    pub(super) fn tick_eating(&mut self, player: &PlayerHandle, context: &mut PlayerContext) {
        self.validate_eating(player, context);
        let Some(active) = &mut context.life.eating else {
            return;
        };
        active.remaining -= 1;
        if active.remaining != 0 {
            return;
        }
        let rule = food(active.item).expect("admitted food");
        let slot = active.slot;
        let inv = self.inventories.get_mut(&player.id).expect("active hand");
        player.outbox.push(&wire::entity_event(9));
        if context.game_mode != GameMode::Creative {
            inv.take(slot, 1);
        }
        context.life.vitals.eat(rule.nutrition, rule.saturation);
        context.life.stop_eating(player);
        player
            .outbox
            .push(&packets::inventory_slot(slot, inv.get(slot)));
    }
}
