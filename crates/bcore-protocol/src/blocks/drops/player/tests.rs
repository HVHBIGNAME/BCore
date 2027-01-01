use super::*;
use crate::blocks::drops::native::VERSIONS;
use crate::blocks::stack::plain_for;
use crate::packet::read_frame;
use crate::protocol_26_3::translate_outbound_play_packet_26_2_to_26_3;
use bcore_registry::item;
use bcore_worldgen::loot::LootEngine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

fn capture() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let bytes = include_bytes!("../../../../data/player_drop_26_3.json");
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            "6e506b389757b46de8ec124d2faed13e6d211d2631652c51bd9a22c80c0101bc"
        );
        let data: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["schema"], "bcore.player-drop.v1");
        assert_eq!(data["repeat_matches"], true);
        assert_eq!(
            data["26.2"]["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256
        );
        assert_eq!(
            data["26.3"]["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256_26_3
        );
        data
    })
}

fn pose(player: &PlayerHandle, seed: &Value) -> PlayerContext {
    let mut ctx = player.context();
    ctx.position = [-16.25, 65.5, 31.875];
    ctx.drop_random = Some(LegacyRandom::new(seed.as_str().unwrap().parse().unwrap()));
    ctx
}

fn check(drop: &Drop, row: &Value) {
    assert_eq!(row[0], drop.stack.count());
    assert_eq!(row[2], drop.delay);
    assert_eq!(row[3], drop.thrower.is_some());
    assert_eq!(drop.entity.owner, None);
    if let Some(thrower) = drop.thrower {
        assert_eq!(
            u128::from_be_bytes(thrower),
            0xa1b1b4de45be3659b2e15c9a1693e63b
        );
    }
    let Position { x, y, z } = drop.entity.position;
    let [dx, dy, dz] = drop.motion;
    for (i, actual) in [x, y, z, dx, dy, dz].into_iter().enumerate() {
        let expected =
            f64::from_bits(u64::from_str_radix(row[1][i].as_str().unwrap(), 16).unwrap());
        // Math.sin/cos can differ by an ulp from the platform libm. The
        // other coordinates, including every death vector, have no such call.
        if (i == 3 || i == 5) && dy != f64::from(0.2f32) {
            assert!(
                (actual - expected).abs() <= 1e-16,
                "{i}: {actual} vs {expected}, {row}"
            );
        } else {
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "{i}: {actual} vs {expected}, {row}"
            );
        }
    }
}

#[test]
fn all_player_drop_modes_match_native_vectors_continuation_and_spawn_packets() {
    let data = capture();
    let rows = data["rules"]["samples"].as_array().unwrap();
    assert_eq!(rows.len(), 420);
    let server = ServerState::default();
    let player = server.join("Builder", [0xff; 16]);
    let mut drops = Drops::default();
    let before = drops.scatter.states();
    for (index, row) in rows.iter().enumerate() {
        let mut ctx = pose(&player, &row[0]);
        ctx.rotation = serde_json::from_value(row[1].clone()).unwrap();
        if row[2] == 1.27 {
            ctx.set_shift(true, &server.world().blocks());
        }
        let cause =
            [Cause::Throw, Cause::Overflow, Cause::Death][row[3].as_u64().unwrap() as usize];
        let bread = plain_for(VERSIONS[0], item::BREAD, 13).unwrap();
        assert!(drops.player_drop(&player, &mut ctx, bread, cause));
        let mut drop = drops.items.pop().unwrap();
        check(&drop, &row[4]);
        assert_eq!(row[5], ctx.drop_random.unwrap().next_long().to_string());
        if index < 60 {
            let id = 513 + index as i32;
            drop.entity.id = id;
            drop.uuid = (0x123456789abc4def8123456789ab0000_u128 + id as u128).to_be_bytes();
            let (packet, body) = read_frame(&mut drop.pairing().as_slice()).unwrap();
            let modern = translate_outbound_play_packet_26_2_to_26_3(packet, &body).unwrap();
            for (version, (packet, body)) in [("26.2", (packet, body)), ("26.3", modern)] {
                let expected = &data[version]["packets"][format!("spawn_{id}")];
                assert_eq!(expected[1], packet);
                assert_eq!(
                    expected[2],
                    body.iter().map(|b| format!("{b:02x}")).collect::<String>()
                );
            }
        }
    }
    assert_eq!(drops.scatter.states(), before);
}

#[test]
fn native_drop_all_and_explicit_throws_preserve_slot_and_draw_order() {
    let player = ServerState::default().join("Builder", [9; 16]);
    for version in VERSIONS {
        for kind in ["deaths", "series"] {
            let rows = capture()["rules"][kind].as_array().unwrap();
            assert_eq!(rows.len(), 7);
            for row in rows {
                let mut ctx = pose(&player, &row[0]);
                let mut drops = Drops::default();
                let bread = |n| plain_for(version, item::BREAD, n).unwrap();
                if kind == "deaths" {
                    let mut inv = Inventory::default();
                    inv.select(7);
                    for slot in [40, 35, 9, 18, 8, 7, 0] {
                        inv.set(slot, Some(bread(slot + 1)));
                    }
                    inv.drop_on_death(|s| drops.on_death(&player, &mut ctx, s));
                    assert_eq!(inv.clear(None, 0), 0);
                } else {
                    ctx.rotation = [0., 21.];
                    for n in [1, 12, 7, 0, 64, 2, 3] {
                        if n == 7 {
                            assert!(drops.player_drop(
                                &player,
                                &mut ctx,
                                bread(n),
                                Cause::Overflow
                            ));
                        } else {
                            drops.throw(&player, &mut ctx, bread(1).with_count(n.into()));
                        }
                    }
                }
                let expected = row[1].as_array().unwrap();
                assert_eq!(drops.items.len(), expected.len());
                for (item, sample) in drops.items.iter().zip(expected) {
                    check(item, sample);
                }
                assert_eq!(row[2], ctx.drop_random.unwrap().next_long().to_string());
            }
        }
    }
}

#[test]
fn vanishing_curse_removes_applied_enchantments_before_drop_capacity_checks() {
    for version in VERSIONS {
        let engine = LootEngine::vanilla_for(version.worldgen()).unwrap();
        let mut inv = Inventory::default();
        for slot in [0, 1, 8, 9, 35, 40] {
            let mut data = json!({"id":"minecraft:iron_pickaxe","count":1});
            if slot == 1 {
                data["id"] = json!("minecraft:enchanted_book");
                data["components"] =
                    json!({"minecraft:stored_enchantments":{"minecraft:vanishing_curse":1}});
            } else if slot != 8 {
                data["components"] =
                    json!({"minecraft:enchantments":{"minecraft:vanishing_curse":1}});
            }
            inv.set(slot, engine.item_stack_from_json(&data).unwrap());
        }
        let mut attempts = Vec::new();
        inv.drop_on_death(|item| {
            attempts.push(item.id().to_owned());
            false
        });
        assert_eq!(
            attempts,
            ["minecraft:enchanted_book", "minecraft:iron_pickaxe"]
        );
        for sample in capture()["rules"]["curse"].as_array().unwrap() {
            assert_eq!(
                sample[1],
                inv.get(sample[0].as_u64().unwrap() as u8).is_none()
            );
        }
    }
}

#[test]
fn creative_drops_follow_the_native_listener_budget_including_empty_requests() {
    let data: Value =
        serde_json::from_slice(include_bytes!("../../../../data/creative_drop_26_3.json")).unwrap();
    let cases = data["rules"]["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 90);
    let player = ServerState::default().join("Builder", [0x55; 16]);
    let mut ctx = pose(&player, &json!("-42"));
    let mut now = 0;
    let mut drops = Drops::default();
    for row in cases {
        now += row[0].as_i64().unwrap();
        let valid = row[1] == true && row[2].as_i64().unwrap() < 0;
        let admitted = valid && ctx.creative_drops.admit(now);
        let count = row[3].as_u64().unwrap() as u8;
        let before = drops.items.len();
        if admitted && count > 0 {
            drops.throw(
                &player,
                &mut ctx,
                plain_for(VERSIONS[1], item::BREAD, count).unwrap(),
            );
        }
        assert_eq!(row[4], ctx.creative_drops.count, "{row}");
        assert_eq!(row[5], drops.items.len() > before, "{row}");
    }
    assert_eq!(drops.items.len(), 77);
    assert_eq!(
        data["rules"]["continuation"],
        ctx.drop_random.unwrap().next_long().to_string()
    );
}

#[test]
fn per_profile_streams_ignore_session_ids_worldgen_and_failed_deaths() {
    let server = ServerState::default();
    let a = server.join("Builder", [1; 16]);
    let b = server.join("Viewer", [1; 16]);
    let mut ctx = a.context();
    let mut other = b.context();
    let mut drops = Drops::default();
    let stack = plain_for(VERSIONS[0], item::BREAD, 1).unwrap();
    drops.throw(&a, &mut ctx, stack.clone());
    let after = ctx.drop_random.as_ref().unwrap().state();
    drops.throw(&b, &mut other, stack.clone());
    assert_ne!(after, other.drop_random.unwrap().state());
    assert_ne!(drops.items[0].thrower, drops.items[1].thrower);
    while drops.has_room() {
        drops.mined(bcore_core::BlockPos::ZERO, item::BREAD, true);
    }
    assert!(!drops.on_death(&a, &mut ctx, stack));
    assert_eq!(after, ctx.drop_random.unwrap().state());
}
