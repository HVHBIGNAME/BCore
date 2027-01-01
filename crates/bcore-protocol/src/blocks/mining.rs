//! Survival mining with an unenchanted hand or a plain block item. Track the
//! original state and tool until STOP; ABORT never pays out a drop.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use bcore_core::BlockPos;
use bcore_worldgen::block_entity::ChestKind;
use serde::Deserialize;

use super::{bindings, collision, packets, runtime::BlockOwner, PlayerContext};
use crate::gameplay::GameMode;
use crate::shared::{PlayerHandle, PlayerId, ServerState};
use crate::world_state::{PublishedBlocks, WorldError, WorldUpdates};

#[derive(Debug, Clone, Copy)]
struct MiningRule {
    hardness: f32,
    requires_tool: bool,
    drop: Option<u32>,
}

fn rules() -> &'static BTreeMap<u32, MiningRule> {
    #[derive(Deserialize)]
    struct Row {
        hardness: f32,
        requires_tool: bool,
        drop: String,
    }
    #[derive(Deserialize)]
    struct Capture {
        jar_sha256_26_2: String,
        jar_sha256_26_3: String,
        rules: BTreeMap<String, Row>,
    }
    static RULES: OnceLock<BTreeMap<u32, MiningRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let data: Capture = serde_json::from_str(include_str!("../../data/mining_26_3.json"))
            .expect("native dry mining rules");
        assert_eq!(data.jar_sha256_26_2, bcore_registry::SERVER_JAR_SHA256);
        assert_eq!(data.jar_sha256_26_3, bcore_registry::SERVER_JAR_SHA256_26_3);
        assert_eq!(data.rules.len(), 248);
        let mut result = BTreeMap::new();
        for s in &bcore_registry::vanilla().states {
            if let Some(kind) = ChestKind::from_state(s.id) {
                let item = bcore_registry::registry_id("ITEM", kind.id()).expect("chest item");
                result.insert(
                    s.id,
                    MiningRule {
                        hardness: 2.5,
                        requires_tool: false,
                        drop: Some(item),
                    },
                );
                continue;
            }
            let Some(row) = data.rules.get(s.name.trim_start_matches("minecraft:")) else {
                continue;
            };
            assert!(bindings::basic_state(s.id) && row.hardness >= 0.0);
            let drop = (!row.drop.is_empty()).then(|| {
                let id = bcore_registry::registry_id("ITEM", &format!("minecraft:{}", row.drop))
                    .expect("drop item");
                assert!(bindings::block_item(id, 1).is_some());
                id
            });
            result.insert(
                s.id,
                MiningRule {
                    hardness: row.hardness,
                    requires_tool: row.requires_tool,
                    drop,
                },
            );
        }
        for row in bindings::poplar() {
            for state in row.states {
                result.insert(
                    state,
                    MiningRule {
                        hardness: row.hardness,
                        requires_tool: false,
                        drop: Some(row.item),
                    },
                );
            }
        }
        result
    })
}

impl MiningRule {
    fn damage(self, ground: bool, submerged: bool) -> f32 {
        if self.hardness == 0.0 {
            return 1.0;
        }
        let mut speed = 1.0f32;
        if submerged {
            speed *= 0.2;
        }
        if !ground {
            speed /= 5.0;
        }
        speed / self.hardness / if self.requires_tool { 100.0 } else { 30.0 }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Mining {
    pub(super) position: BlockPos,
    pub(super) face: u8,
    interaction_epoch: u64,
    state: u32,
    held: Option<u32>,
    started: i64,
    overlay: i32,
    stage: u8,
}

fn progress(
    rule: MiningRule,
    context: &PlayerContext,
    updates: &PublishedBlocks<'_>,
    ticks: i64,
) -> f32 {
    let version = updates.version();
    let submerged = context.contact(updates).is_some_and(|c| c.submerged);
    let ground = collision::sweep(
        version,
        |p| updates.loaded_block(p),
        context.body(),
        [0.; 3],
    )
    .is_some_and(|m| m.grounded);
    rule.damage(ground, submerged) * (ticks.max(0) as f32)
}

impl Mining {
    pub(super) fn overlay(&self, server: &ServerState, player: PlayerId, stage: u8) {
        server.send_to_chunk(
            self.position.chunk(),
            Some(player),
            &packets::encode_cracks(self.overlay, self.position, stage),
        );
    }
}

impl BlockOwner {
    fn held(&self, player: PlayerId) -> Option<u32> {
        let inv = self.inventories.get(&player)?;
        inv.get(inv.selected).map(|s| s.gameplay_id())
    }

    pub(super) fn cancel_mining(&mut self, server: &ServerState, player: PlayerId) {
        if let Some(work) = self.mining.remove(&player) {
            work.overlay(server, player, 255);
        }
    }

    pub(super) fn tick_mining(&mut self, server: &ServerState, updates: &PublishedBlocks<'_>) {
        if self.mining.is_empty() {
            return;
        }
        let now = server.clock_snapshot().game_time;
        let inventories = &self.inventories;
        self.mining.retain(|&id, work| {
            let current = server
                .player(id)
                .filter(|player| !player.is_kicked())
                .map(|player| player.context());
            let held = inventories
                .get(&id)
                .and_then(|inv| inv.get(inv.selected))
                .map(|s| s.gameplay_id());
            let Some(ctx) = current.filter(|ctx| {
                ctx.game_mode == GameMode::Survival
                    && ctx.interaction_epoch == work.interaction_epoch
                    && ctx.can_edit(work.position)
                    && held == work.held
                    && updates.loaded_block(work.position) == Some(work.state)
                    && now - work.started <= 36_000
            }) else {
                work.overlay(server, id, 255);
                return false;
            };
            let damage = progress(rules()[&work.state], &ctx, updates, now - work.started + 1);
            let stage = ((damage * 10.) as u8).min(9);
            if stage != work.stage {
                work.overlay(server, id, stage);
                work.stage = stage;
            }
            let elapsed = now - work.started;
            if elapsed > 0 && updates.version() == crate::chunk_store::ChunkStoreVersion::V26_3 {
                server.send_to_chunk(
                    work.position.chunk(),
                    None,
                    &packets::mining_event(work.position, work.face, elapsed % 4 == 0),
                );
            }
            true
        });
    }

    pub(super) fn mine(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        ctx: &mut PlayerContext,
        action: u8,
        pos: BlockPos,
        face: u8,
    ) -> Result<(), WorldError> {
        let pending = self.mining.get(&player.id).copied();
        self.cancel_mining(server, player.id);
        if action == 1 || !ctx.can_edit(pos) {
            return Ok(());
        }
        let Some(state) = updates.loaded_block(pos) else {
            return Ok(());
        };
        let Some(&rule) = rules().get(&state) else {
            return Ok(());
        };
        let now = server.clock_snapshot().game_time;
        let held = self.held(player.id);
        match action {
            0 => {
                let damage = progress(rule, ctx, &server.world().blocks(), 1);
                if damage < 1.0 {
                    self.mining.insert(
                        player.id,
                        Mining {
                            position: pos,
                            face,
                            interaction_epoch: ctx.interaction_epoch,
                            state,
                            held,
                            started: now,
                            overlay: crate::entity::next_runtime_id(),
                            stage: 255,
                        },
                    );
                    return Ok(());
                }
            }
            2 => {
                let Some(job) = pending else { return Ok(()) };
                if job.position != pos
                    || job.interaction_epoch != ctx.interaction_epoch
                    || job.state != state
                    || job.held != held
                    || now - job.started > 36_000
                    || progress(rule, ctx, &server.world().blocks(), now - job.started + 1) < 0.7
                {
                    return Ok(());
                }
            }
            _ => return Ok(()),
        }
        if ChestKind::from_state(state).is_some() {
            if self.break_chest(server, updates, player, ctx, pos, state)? {
                ctx.life.exhaust(0.005);
            }
            return Ok(());
        }
        // Reserve capacity before world mutation so overload cannot lose loot.
        let block_drops = server.rule(crate::game_rules::Rule::BlockDrops);
        if block_drops && rule.drop.is_some() && !self.drops.has_room() {
            return Ok(());
        }
        if let Some(edit) = updates.edit_block(pos, state, bcore_registry::block_state::AIR)? {
            self.publish(server, player.id, &edit)?;
            if let Some(item) = rule.drop {
                ctx.life.exhaust(0.005);
                self.drops.mined(pos, item, block_drops);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bcore_registry::block_state;
    #[test]
    fn dry_mining_rules_exclude_bedrock_and_preserve_harvest_conditions() {
        let map = rules();
        assert_eq!(map.len(), 363 + 48 + 13);
        for row in bindings::poplar() {
            for state in row.states {
                let rule = map[&state];
                assert_eq!(rule.drop, Some(row.item));
                assert_eq!(rule.damage(true, false), 1. / 60.);
            }
        }
        assert!(!map.contains_key(&block_state::BEDROCK));
        let native: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../../../bcore-worldgen/tests/data/chest_edit_26_3.json"
        ))
        .unwrap();
        for (i, row) in native["rules"]["states"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let id = native["26.2"]["ids"][i + 5].as_u64().unwrap() as u32;
            let rule = map[&id];
            assert_eq!(rule.hardness, row[4].as_f64().unwrap() as f32);
            assert_eq!(row[5], rule.requires_tool);
            assert_eq!(
                bindings::chest_item(rule.drop.unwrap()),
                ChestKind::from_state(id)
            );
            assert!(rule.damage(true, false) * 52. < 0.7);
            assert!(rule.damage(true, false) * 53. >= 0.7);
        }
        let stone = map[&block_state::STONE];
        assert_eq!(stone.drop, None);
        assert!(stone.damage(true, false) * 100.0 < 0.7);
        let dirt = map[&block_state::DIRT];
        assert_eq!(map[&block_state::GRASS_BLOCK].drop, dirt.drop);
        assert_eq!(
            dirt.drop,
            bcore_registry::registry_id("ITEM", "minecraft:dirt")
        );
        assert_eq!(dirt.damage(true, false), 1. / 15.);
        assert!(dirt.damage(true, false) * 10. < 0.7);
        assert!(dirt.damage(true, false) * 11. >= 0.7);
        assert!(dirt.damage(false, true) * 15. < 0.05);
    }
}
