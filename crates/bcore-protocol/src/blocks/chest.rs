//! Chest windows, owned by the same FIFO as movement and player slots.
mod edit;
use std::sync::{Arc, OnceLock};

use bcore_core::BlockPos;
use bcore_worldgen::block_entity::ChestKind;
use bcore_worldgen::generation::ChestLayout;
use bcore_worldgen::loot::LootRng;
use serde::Deserialize;

use super::inventory::{ChestView, Inventory};
use super::packets::{self, chest as wire, BlockHit, Click};
use super::{stack, BlockOwner, PlayerContext};
use crate::chunk_store::ChunkStoreVersion;
use crate::gameplay::GameMode;
use crate::shared::{PlayerHandle, PlayerId, ServerState};
use crate::world_state::{WorldError, WorldUpdates};

const CAPTURE: &[u8] = include_bytes!("../../data/chest_menu_26_3.json");

#[derive(Deserialize)]
struct Rules {
    jar_sha256: String,
    conductors: Vec<(u32, u8)>,
}

fn blocked(version: ChunkStoreVersion, state: u32) -> bool {
    #[derive(Deserialize)]
    struct Capture {
        #[serde(rename = "26.2")]
        old: Rules,
        #[serde(rename = "26.3")]
        new: Rules,
    }
    static TABLE: OnceLock<Capture> = OnceLock::new();
    let data = TABLE.get_or_init(|| {
        let data: Capture = serde_json::from_slice(CAPTURE).expect("native chest predicates");
        assert_eq!(data.old.jar_sha256, bcore_registry::SERVER_JAR_SHA256);
        assert_eq!(data.new.jar_sha256, bcore_registry::SERVER_JAR_SHA256_26_3);
        data
    });
    let (rules, id) = match version {
        ChunkStoreVersion::V26_2 => (&data.old, state),
        ChunkStoreVersion::V26_3 => {
            let Some(id) = bcore_registry::remap_worldgen_state_to_26_3(state) else {
                return true;
            };
            (&data.new, id)
        }
    };
    let run = rules.conductors.partition_point(|&(end, _)| end < id);
    !matches!(rules.conductors.get(run), Some((_, 0)))
}

impl ChestView {
    fn valid(&self, ctx: &PlayerContext) -> bool {
        self.epoch == ctx.interaction_epoch && self.layout.positions().all(|p| ctx.can_reach(p, 4.))
    }
}

fn supported<T>(
    pos: BlockPos,
    result: Result<Option<T>, WorldError>,
) -> Result<Option<T>, WorldError> {
    match result {
        Err(WorldError::Generation(bcore_worldgen::GenerationError::BlockEntityFailed {
            detail,
            ..
        })) => {
            eprintln!("[bcore] chest at {pos:?} unavailable: {detail}");
            Ok(None)
        }
        other => other,
    }
}

fn send_sound(
    player: &PlayerHandle,
    center: [f64; 3],
    mut positions: impl Iterator<Item = BlockPos>,
    sound: &[u8],
) {
    let ctx = player.context();
    if !player.is_kicked()
        && positions.any(|p| ctx.has_chunk(p))
        && ctx
            .position
            .into_iter()
            .zip(center)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f64>()
            < 16. * 16.
    {
        player.outbox.push(sound);
    }
}

impl BlockOwner {
    pub(super) fn viewing(&self, id: PlayerId) -> Option<&ChestView> {
        self.inventories.get(&id)?.chest()
    }

    pub(super) fn open_chest(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        ctx: &mut PlayerContext,
        hit: BlockHit,
    ) -> Result<bool, WorldError> {
        let pos = hit.pos;
        if !packets::hit_is_valid(hit) || !ctx.can_reach(pos, 1.) {
            return Ok(false);
        }
        let spectator = ctx.game_mode == GameMode::Spectator;
        let holding = self
            .inventories
            .get(&player.id)
            .is_some_and(|i| i.get(i.selected).is_some() || i.get(40).is_some());
        if !spectator && ctx.motion.shift && holding {
            return Ok(false);
        }
        let layout = updates.chest_layout(pos, |p| {
            p.y < crate::chunk::MAX_Y
                && updates
                    .loaded_block(packets::adjacent(p, 1))
                    .is_none_or(|s| blocked(server.world().version(), s))
        });
        let Some(layout) = layout else {
            return Ok(false);
        };
        if !layout
            .positions()
            .all(|p| ctx.has_chunk(p) && super::in_world(p))
        {
            return Ok(false);
        }
        let Some(slots) = supported(pos, updates.open_chest(layout, spectator, stack::admitted))?
        else {
            return Ok(false);
        };
        ctx.life.stop_eating(player);
        self.cancel_mining(server, player.id);
        let inv = self.inventories.entry(player.id).or_default();
        inv.close();
        let window = inv.open_chest(layout, slots, ctx.interaction_epoch, spectator);
        let mut frames = wire::open(window, layout);
        frames.extend(inv.content());
        player.outbox.push(&frames);
        if !spectator {
            self.lid_event(server, layout, true);
        }
        Ok(true)
    }

    fn lid_event(&mut self, server: &ServerState, layout: ChestLayout, opening: bool) {
        let count = self
            .inventories
            .values()
            .filter_map(Inventory::chest)
            .filter(|view| view.layout == layout && !view.spectator)
            .count();
        if layout.kind() == ChestKind::Trapped {
            server.update_trapped_chest(layout, count);
        }
        if (opening && count == 1) || (!opening && count == 0) {
            if let Some(center) = layout.sound_center() {
                let pitch = self.sound_random.next_float() * 0.1 + 0.9;
                let sound = wire::sound(center, opening, pitch, self.sound_seeds.next_long());
                for player in server.players() {
                    send_sound(&player, center, layout.positions(), &sound);
                }
            }
        }
        for pos in layout.positions() {
            server.send_to_chunk(
                pos.chunk(),
                None,
                &wire::lid(pos, layout.kind(), count as u8),
            );
        }
    }

    pub(super) fn close_chest(&mut self, server: &ServerState, id: PlayerId, forced: bool) {
        let Some(inv) = self.inventories.get_mut(&id) else {
            return;
        };
        let Some(view) = inv.chest().cloned() else {
            return;
        };
        inv.close();
        if let Some(player) = server.player(id) {
            if forced {
                player.outbox.push(&wire::close(view.window));
            }
            if !forced {
                self.drops.drop_remainder(inv, &player.context(), server);
            }
            player.outbox.push(&inv.content());
        }
        if !view.spectator {
            self.lid_event(server, view.layout, false);
        }
    }

    pub(super) fn validate_chest(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        ctx: &PlayerContext,
    ) {
        if self.viewing(player.id).is_some_and(|view| !view.valid(ctx)) {
            self.close_chest(server, player.id, true);
        }
    }

    pub(super) fn click_chest(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        ctx: &PlayerContext,
        click: Click,
    ) -> Result<(), WorldError> {
        let id = player.id;
        let before = &self.inventories[&id];
        let view = before.chest().expect("active chest");
        let layout = view.layout;
        if !view.valid(ctx) || updates.chest_layout(layout.first(), |_| false) != Some(layout) {
            self.close_chest(server, id, true);
            return Ok(());
        }
        let mut after = before.clone();
        let dropped = after.click(
            click,
            ctx.game_mode,
            self.drops.can_throw(ctx, &server.world().blocks()),
        );
        let slots = &after.chest().expect("click keeps window").slots;
        let offhand_changed = before.get(40) != after.get(40);
        if !Arc::ptr_eq(slots, &view.slots) {
            // Nothing escapes the draft until the Level has accepted the transfer.
            if !updates.replace_chest_slots(layout, &view.slots, slots)? {
                self.close_chest(server, id, true);
                return Ok(());
            }
            self.sync_chest(server, layout, id, slots);
        }
        if let Some(stack) = dropped {
            self.drops.throw(ctx, stack);
        }
        if offhand_changed || click.button == 40 {
            player
                .outbox
                .push(&packets::inventory_slot(40, after.get(40)));
        }
        player.outbox.push(&after.content());
        self.inventories.insert(id, after);
        Ok(())
    }

    fn sync_chest(
        &mut self,
        server: &ServerState,
        layout: ChestLayout,
        sender: PlayerId,
        slots: &Arc<[stack::Slot]>,
    ) {
        for (&id, inv) in &mut self.inventories {
            if id == sender || inv.chest().is_none_or(|view| view.layout != layout) {
                continue;
            }
            let Some(player) = server.player(id) else {
                continue;
            };
            if !player.is_kicked() && inv.chest().unwrap().valid(&player.context()) {
                inv.update_chest(Arc::clone(slots));
                player.outbox.push(&inv.content());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bcore_core::BlockPos;
    use bcore_worldgen::loot::LootEngine;
    use serde_json::Value;

    #[test]
    fn both_ranges_match_all_native_positive_negative_and_diagonal_eye_offsets() {
        let data: Value = serde_json::from_slice(CAPTURE).unwrap();
        let rows = data["rules"]["distances"].as_array().unwrap();
        assert_eq!(rows.len(), 144);
        let pos = BlockPos::new(-17, 65, 32);
        let mut ctx = PlayerContext {
            player_loaded: true,
            loaded: Arc::new([(-2, 2)].into()),
            ..PlayerContext::default()
        };
        let mut inventory = Inventory::default();
        inventory.open_chest(ChestLayout::single(pos), vec![None; 27].into(), 0, false);
        let view = inventory.chest().unwrap();
        for row in rows {
            ctx.game_mode = if row[0] == 4.5 {
                GameMode::Survival
            } else {
                GameMode::Creative
            };
            let [dx, dy, dz]: [f64; 3] = serde_json::from_value(row[1].clone()).unwrap();
            ctx.position = [-16.5 + dx, 65.5 - ctx.eye_height() + dy, 32.5 + dz];
            assert_eq!(row[2], ctx.can_reach(pos, 1.), "open: {row}");
            assert_eq!(row[3], view.valid(&ctx), "still valid: {row}");
        }
        ctx.position = [-16.5, 65., 32.5];
        assert!(view.valid(&ctx));
        ctx.loaded = Default::default();
        assert!(!view.valid(&ctx));
    }

    #[test]
    fn either_half_out_of_reach_or_undelivered_invalidates_the_double_window() {
        let data: Value = serde_json::from_str(include_str!(
            "../../../bcore-worldgen/tests/data/double_chest_26_3.json"
        ))
        .unwrap();
        let rows = data["rules"]["distances"].as_array().unwrap();
        assert_eq!(rows.len(), 114);
        let pos = BlockPos::new(-17, 65, 32);
        let blocks = &bcore_worldgen::structure::template_pool::StructureAssets::bundled().blocks;
        let id = blocks.default_state("chest").unwrap();
        let layout = ChestLayout::resolve(
            pos,
            |p| {
                blocks
                    .with_property(id, "type", if p == pos { "left" } else { "right" })
                    .ok()
            },
            |_| true,
            |_| false,
        )
        .unwrap();
        let mut ctx = PlayerContext {
            player_loaded: true,
            loaded: Arc::new([(-2, 2), (-1, 2)].into()),
            ..Default::default()
        };
        let mut inv = Inventory::default();
        inv.open_chest(layout, vec![None; 54].into(), 0, false);
        let view = inv.chest().unwrap();
        for row in rows {
            ctx.game_mode = if row[0] == 4.5 {
                GameMode::Survival
            } else {
                GameMode::Creative
            };
            ctx.position = [
                -16.5 + row[1].as_f64().unwrap(),
                65.5 - ctx.eye_height(),
                32.5 + row[2].as_f64().unwrap(),
            ];
            assert_eq!(row[3], ctx.can_reach(pos, 1.), "open: {row}");
            assert_eq!(row[4], view.valid(&ctx), "still valid: {row}");
        }
        ctx.position = [-16.5, 65., 32.5];
        assert!(view.valid(&ctx));
        for key in [(-2, 2), (-1, 2)] {
            ctx.loaded = Arc::new([key].into());
            assert!(!view.valid(&ctx));
        }
    }

    #[test]
    fn native_lid_predicates_and_shared_item_limits_are_indexed_in_the_right_release() {
        let data: Value = serde_json::from_slice(CAPTURE).unwrap();
        let engine = LootEngine::vanilla().unwrap();
        for v in [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3] {
            let rules = &data[v.minecraft()];
            let mut state = 0;
            for row in rules["conductors"].as_array().unwrap() {
                let end = row[0].as_u64().unwrap() as u32;
                assert!(end >= state);
                for id in state..=end {
                    let internal = if v == ChunkStoreVersion::V26_3 {
                        bcore_registry::remap_26_3_state_to_worldgen(id).unwrap()
                    } else {
                        id
                    };
                    assert_eq!(blocked(v, internal), row[1] == 1, "{v:?} {id}");
                }
                state = end + 1;
            }
            assert_eq!(state as usize, v.block_state_count());
            let mut id = 0;
            let mut common = 0;
            for row in rules["limits"].as_array().unwrap() {
                let end = row[0].as_u64().unwrap() as u32;
                for native in id..=end {
                    let internal = if v == ChunkStoreVersion::V26_3 {
                        let Some(n) = bcore_registry::remap_item_26_3_to_26_2(native) else {
                            continue;
                        };
                        n
                    } else {
                        native
                    };
                    let name = bcore_registry::registry_key("ITEM", internal).unwrap();
                    let stack = engine.item_stack(name, 1).unwrap();
                    assert_eq!(row[1], stack.max_stack_size(), "{v:?} {name}");
                    common += 1;
                }
                id = end + 1;
            }
            assert_eq!(common, 1537);
            assert_eq!(
                id,
                if v == ChunkStoreVersion::V26_3 {
                    1658
                } else {
                    1537
                }
            );
        }
    }
}
