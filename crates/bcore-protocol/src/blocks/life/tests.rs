use super::*;
use crate::blocks::packets::{parse, BlockPacket, SB_CLIENT_COMMAND};
use crate::blocks::stack::plain;
use crate::command::PlayerCommand;
use crate::packet::read_frame;
use crate::protocol::{Packet, ProtocolVersion};
use crate::protocol_26_3::{
    gameplay_tests::{player_capture, player_packet, sample},
    translate_outbound_play_packet_26_2_to_26_3,
};
use crate::world::Movement;
use serde_json::{from_value, Value};

mod game_rules;

const OLD: ProtocolVersion = ProtocolVersion::V26_2;
const NEW: ProtocolVersion = ProtocolVersion::V26_3;

fn check_snapshot(v: &Vitals, damage: f32, expected: &Value) {
    let snapshot: (f32, i32, f32, f32, u8, f32) = from_value(expected.clone()).unwrap();
    assert_eq!(
        (
            v.health,
            v.food,
            v.saturation,
            v.exhaustion,
            v.timer,
            damage
        ),
        snapshot
    );
}

#[test]
fn hunger_regeneration_and_starvation_match_both_servers() {
    let rows = player_capture()["rules"]["hunger"].as_array().unwrap();
    assert_eq!(rows.len(), 161);
    for row in rows {
        let mode = Difficulty::parse(&row[0].as_str().unwrap().to_ascii_lowercase()).unwrap();
        let [health, food, saturation, exhaustion]: [f32; 4] = from_value(row[1].clone()).unwrap();
        let mut v = Vitals {
            health,
            food: food as i32,
            saturation,
            ..Vitals::default()
        };
        v.exhaust(exhaustion);
        let mut damage = 0.;
        for _ in 0..row[2].as_u64().unwrap() {
            if v.tick_food(mode, true) {
                damage += 1.;
            }
        }
        check_snapshot(&v, damage, &row[3]);
    }
}

#[test]
fn peaceful_regeneration_has_its_own_tick_schedule() {
    let mut v = Vitals {
        health: 10.,
        food: 15,
        ..Vitals::default()
    };
    let rows = player_capture()["rules"]["motion"]["peaceful"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 12);
    for age in 1..=60 {
        v.peaceful(age);
        if age % 5 == 0 {
            let row = &rows[(age / 5 - 1) as usize];
            assert_eq!(row[0], age);
            check_snapshot(&v, 0., &row[1]);
        }
    }
}

#[test]
fn all_plain_foods_use_their_native_durations_and_saturation() {
    let rows = player_capture()["rules"]["foods"].as_object().unwrap();
    assert_eq!(rows.len(), 27);
    for (key, row) in rows {
        let id = bcore_registry::registry_id("ITEM", key).unwrap();
        assert_eq!(
            bcore_registry::remap_item_26_2_to_26_3(id),
            bcore_registry::registry_id_26_3("ITEM", key)
        );
        let rule = food(id).unwrap();
        assert_eq!(
            rule.ticks,
            if key == "minecraft:dried_kelp" {
                16
            } else {
                32
            }
        );
        let mut v = Vitals {
            food: 15,
            saturation: 1.25,
            ..Vitals::default()
        };
        v.eat(rule.nutrition, rule.saturation);
        check_snapshot(&v, 0., &row["after"]);
    }
    for key in [
        "minecraft:stone",
        "minecraft:golden_apple",
        "minecraft:mushroom_stew",
    ] {
        assert!(food(bcore_registry::registry_id("ITEM", key).unwrap()).is_none());
    }
}

#[test]
fn experience_carries_fractional_points_exactly_like_java() {
    let rows = player_capture()["rules"]["experience"].as_array().unwrap();
    assert_eq!(rows.len(), 60);
    for row in rows {
        let (start, needed, change, level, progress, total): (i32, i32, i32, i32, f32, i32) =
            from_value(row.clone()).unwrap();
        let mut xp = Experience {
            level: start,
            total: 50,
            ..Experience::default()
        };
        assert_eq!(xp.needed(), needed);
        assert!(!xp.set_points(needed));
        assert!(xp.set_points(needed / 2));
        assert!(xp.add_points(change));
        assert_eq!(
            xp,
            Experience {
                level,
                progress,
                total
            },
            "{row}"
        );
    }
    let mut max = Experience {
        level: 1_000_000,
        progress: 0.99,
        total: 10,
    };
    let before = max;
    assert!(!max.add_points(1_000_000));
    assert_eq!(max, before);
}

#[test]
fn effect_ids_intervals_and_single_applications_match_native_observations() {
    for status in Status::ALL {
        let key = bcore_registry::registry_key("MOB_EFFECT", status as u32).unwrap();
        assert_eq!(Status::parse(key), Some(status));
        assert_eq!(
            bcore_registry::registry_id_26_3("MOB_EFFECT", key),
            Some(status as u32)
        );
    }
    let rows = player_capture()["rules"]["effects"].as_array().unwrap();
    assert_eq!(rows.len(), 56);
    for row in rows {
        let status = Status::parse(row[0].as_str().unwrap()).unwrap();
        let amp = row[1].as_u64().unwrap() as u8;
        assert_eq!(row[2], status.instant());
        let schedule: String = (1..=100)
            .map(|t| if status.due(t, amp) { '1' } else { '0' })
            .collect();
        assert_eq!(row[3], schedule);
        let mut v = Vitals {
            health: 10.,
            food: 12,
            saturation: 1.,
            ..Vitals::default()
        };
        let damage = status
            .apply(amp, &mut v, GameMode::Survival)
            .map_or(0., |(_, amount)| amount);
        check_snapshot(&v, damage, &row[4]);
    }
}

#[test]
fn native_damage_effect_item_use_and_difficulty_frames() {
    for (name, frame) in [
        ("hurt", wire::hurt()),
        ("fall", wire::damage(Damage::Fall)),
        ("fellOutOfWorld", wire::damage(Damage::Void)),
        ("genericKill", wire::damage(Damage::Kill)),
        ("starve", wire::damage(Damage::Starve)),
        ("magic", wire::damage(Damage::Magic)),
        ("wither", wire::damage(Damage::Wither)),
        ("xp", wire::xp(0.625, 37, 1234)),
        (
            "effect_false",
            wire::effect(Status::Regeneration as i32, 2, 257, false, false),
        ),
        (
            "effect_true",
            wire::effect(Status::Regeneration as i32, 2, 257, true, true),
        ),
        ("remove", wire::remove_effect(Status::Regeneration as i32)),
        ("DEATH", wire::entity_event(3)),
        ("USE_ITEM_COMPLETE", wire::entity_event(9)),
        ("use_0", wire::using(None)),
        ("use_1", wire::using(Some(0))),
        ("use_3", wire::using(Some(1))),
        ("air_-19", wire::air(-19)),
        ("air_0", wire::air(0)),
        ("air_257", wire::air(257)),
        ("air_300", wire::air(300)),
        ("flags_0", wire::flags(0)),
        ("flags_1", wire::flags(1)),
        ("flags_3", wire::flags(3)),
        ("flags_9", wire::flags(9)),
        ("PEACEFUL", Difficulty::Peaceful.packet()),
        ("EASY", Difficulty::Easy.packet()),
        ("NORMAL", Difficulty::Normal.packet()),
        ("HARD", Difficulty::Hard.packet()),
    ] {
        let (id, payload) = read_frame(&mut frame.as_slice()).unwrap();
        let expected = player_packet(OLD, name);
        assert_eq!(id, expected.0, "{name}");
        assert_eq!(payload, expected.1, "{name}");
        assert_eq!(
            translate_outbound_play_packet_26_2_to_26_3(id, &payload),
            Some(player_packet(NEW, name)),
            "{name}"
        );
    }
    for (name, packet, frame) in [
        (
            "dead",
            Packet::PlaySetHealth,
            crate::gameplay::encode_update_health(0., 17, 0.),
        ),
        ("death", Packet::PlayPlayerCombatKill, wire::death("Test")),
        (
            "respawn",
            Packet::PlayRespawn,
            wire::respawn(123, GameMode::Survival, None),
        ),
        (
            "load_start",
            Packet::PlayGameEvent,
            encode_game_state_change(13, 0.),
        ),
    ] {
        let (id, payload) = read_frame(&mut frame.as_slice()).unwrap();
        assert_eq!(id, packet.id(OLD));
        assert_eq!(payload, sample(OLD, name));
        assert_eq!(
            translate_outbound_play_packet_26_2_to_26_3(id, &payload),
            Some((packet.id(NEW), sample(NEW, name)))
        );
    }
}

#[test]
fn native_player_inputs_require_complete_finite_payloads() {
    let actions = [
        (
            "MAIN_HAND",
            BlockPacket::Use {
                hand: 0,
                sequence: 257,
            },
        ),
        (
            "OFF_HAND",
            BlockPacket::Use {
                hand: 1,
                sequence: 257,
            },
        ),
        ("START_SPRINTING", BlockPacket::Sprint { enabled: true }),
        ("STOP_SPRINTING", BlockPacket::Sprint { enabled: false }),
        ("input", BlockPacket::Input { flags: 0x59 }),
    ];
    for (name, expected) in actions {
        let (id, mut payload) = player_packet(OLD, name);
        assert_eq!(parse(id, &payload).unwrap(), Some(expected));
        for n in 0..payload.len() {
            assert!(parse(id, &payload[..n]).is_err());
        }
        payload.push(0);
        assert!(parse(id, &payload).is_err());
    }
    let (id, mut use_item) = player_packet(OLD, "OFF_HAND");
    use_item[3..7].copy_from_slice(&f32::NAN.to_be_bytes());
    assert!(parse(id, &use_item).is_err());
    assert_eq!(
        parse(SB_CLIENT_COMMAND, &sample(OLD, "request_respawn")).unwrap(),
        Some(BlockPacket::Respawn)
    );
    assert!(parse(SB_CLIENT_COMMAND, &[0, 0]).is_err());
    for (name, expected) in [
        (
            "pos_rot",
            Movement {
                position: Some([-0.5, 67.875, 4.25]),
                rotation: Some([90., -15.]),
                flags: 3,
            },
        ),
        (
            "status",
            Movement {
                position: None,
                rotation: None,
                flags: 2,
            },
        ),
    ] {
        let (id, mut payload) = player_packet(OLD, name);
        assert_eq!(Movement::decode(id, &payload).unwrap(), Some(expected));
        for n in 0..payload.len() {
            assert!(Movement::decode(id, &payload[..n]).is_err());
        }
        payload.push(0);
        assert!(Movement::decode(id, &payload).is_err());
    }
    let (id, mut pos) = player_packet(OLD, "pos_rot");
    pos[0..8].copy_from_slice(&f64::INFINITY.to_be_bytes());
    assert!(Movement::decode(id, &pos).is_err());
}

#[test]
fn damage_immunity_resistance_and_bypass() {
    let server = ServerState::default();
    let player = server.join("Test", [1; 16]);
    let mut life = Life::default();
    let mode = GameMode::Survival;
    life.hurt(GameMode::Creative, Damage::Fall, 50., &player);
    assert_eq!(life.vitals.health, 20.);
    life.effects.give(&player, Status::Resistance, -1, 0, true);
    life.hurt(mode, Damage::Fall, 5., &player);
    life.hurt(mode, Damage::Magic, 4., &player);
    assert_eq!(life.vitals.health, 16.);
    life.hurt(mode, Damage::Magic, 10., &player);
    assert_eq!(life.vitals.health, 12.);
    for _ in 0..10 {
        life.tick(mode, Difficulty::Easy, &player);
    }
    life.hurt(mode, Damage::Void, 4., &player);
    assert!(life.vitals.health > 8. && life.vitals.health < 9.);
    life.hurt(GameMode::Creative, Damage::Kill, f32::MAX, &player);
    assert_eq!(life.death, Some(Damage::Kill));
    assert!(!life.alive());
}

#[test]
fn stronger_effects_reveal_only_unexpired_weaker_levels() {
    let player = ServerState::default().join("Test", [1; 16]);
    let mut life = Life::default();
    let kind = Status::Resistance;
    for (ticks, amp) in [(-1, 0), (5, 1), (2, 3), (4, 2)] {
        assert!(life.effects.give(&player, kind, ticks, amp, true));
    }
    assert!(!life.effects.give(&player, kind, 1, 3, true));
    player.outbox.drain();
    for amp in [3, 2, 2, 1, 0, 0] {
        life.tick_effects(GameMode::Survival, &player);
        assert_eq!(life.effects.amplifier(kind), Some(amp));
    }
    assert_eq!(
        player.outbox.drain(),
        [
            wire::effect(10, 2, 2, true, false),
            wire::effect(10, 1, 1, true, false),
            wire::effect(10, 0, -1, true, false)
        ]
        .concat()
    );
    assert_eq!(life.effects.clear(&player, Some(kind)), 1);
    assert_eq!(life.effects.clear(&player, None), 0);
    assert_eq!(player.outbox.drain(), wire::remove_effect(10));
}

#[test]
fn health_sync_observes_saturation_crossings_and_exhaustion_cap() {
    let player = ServerState::default().join("Test", [1; 16]);
    let mut v = Vitals::default();
    v.exhaust(41.);
    assert_eq!(v.exhaustion, 40.);
    for _ in 0..4 {
        v.tick_food(Difficulty::Normal, true);
        v.sync(&player);
    }
    assert!(player.outbox.is_empty());
    v.tick_food(Difficulty::Normal, true);
    v.sync(&player);
    v.sync(&player);
    assert_eq!(
        player.outbox.drain(),
        crate::gameplay::encode_update_health(20., 20, 0.)
    );
    v.tick_food(Difficulty::Normal, true);
    v.sync(&player);
    assert_eq!(
        player.outbox.drain(),
        crate::gameplay::encode_update_health(20., 19, 0.)
    );
}

#[test]
fn eating_counts_ticks_per_hand_and_cancels_on_selection_or_teleport() {
    let server = ServerState::default();
    let mut owner = BlockOwner::new(&server).unwrap();
    let player = server.join("Test", [1; 16]);
    let mut ctx = player.context();
    ctx.player_loaded = true;
    let item = bcore_registry::registry_id("ITEM", "minecraft:dried_kelp").unwrap();
    let stack = plain(item, 2).unwrap();
    for (slot, hand) in [(0, 0), (40, 1)] {
        owner
            .inventories
            .entry(player.id)
            .or_default()
            .set(slot, Some(stack.clone()));
        ctx.life.vitals.food = 20;
        owner.start_eating(&server, &player, &mut ctx, hand);
        assert!(ctx.life.eating.is_none());
        ctx.life.vitals.food = 18;
        owner.start_eating(&server, &player, &mut ctx, hand);
        for _ in 0..15 {
            owner.tick_eating(&player, &mut ctx);
        }
        assert_eq!(owner.inventories[&player.id].get(slot), Some(&stack));
        owner.tick_eating(&player, &mut ctx);
        assert!(ctx.life.eating.is_none());
        assert_eq!(ctx.life.vitals.food, 19);
        assert_eq!(
            owner.inventories[&player.id].get(slot),
            plain(item, 1).as_ref()
        );
    }
    owner.start_eating(&server, &player, &mut ctx, 0);
    owner.inventories.get_mut(&player.id).unwrap().selected = 1;
    owner.tick_eating(&player, &mut ctx);
    assert!(ctx.life.eating.is_none());
    owner.start_eating(&server, &player, &mut ctx, 1);
    assert!(ctx.life.eating.is_some());
    ctx.teleport([0., 60., 0.]);
    owner.tick_eating(&player, &mut ctx);
    assert!(ctx.life.eating.is_none());
}

#[test]
fn command_grants_are_atomic_and_recheck_operator_at_execution() {
    let server = ServerState::default();
    let mut owner = BlockOwner::new(&server).unwrap();
    let admin = server.join("Admin", [1; 16]);
    let player = server.join("Test", [2; 16]);
    let mut ctx = player.context();
    ctx.player_loaded = true;
    let item = bcore_registry::registry_id("ITEM", "minecraft:bread").unwrap();
    let mut run =
        |command| owner.player_command(&server, &player, &mut ctx, Some(admin.id), command);
    assert!(run(PlayerCommand::Give { item, count: 1 }).is_err());
    server.add_op("Admin");
    assert!(run(PlayerCommand::Give { item, count: 2303 }).is_ok());
    assert!(run(PlayerCommand::Give { item, count: 2 }).is_err());
    let count = PlayerCommand::Clear {
        item: Some(item),
        limit: 0,
    };
    assert!(run(count).unwrap().ends_with("2303"));
    assert!(run(PlayerCommand::Clear {
        item: None,
        limit: 65
    })
    .unwrap()
    .ends_with("65"));
    assert!(run(count).unwrap().ends_with("2238"));
    server.remove_op("Admin");
    assert!(run(PlayerCommand::Kill).is_err());
    assert!(ctx.life.alive());
}

#[test]
fn death_is_published_once_respawn_invalidates_delivery_and_resets_life() {
    let server = ServerState::default();
    let mut owner = BlockOwner::new(&server).unwrap();
    let player = server.join("Test", [1; 16]);
    let mut ctx = player.context();
    ctx.spawn = [3.5, 65., -8.5];
    ctx.position = [16., 45., 9.];
    ctx.player_loaded = true;
    ctx.life.xp.add_points(500);
    ctx.life
        .effects
        .give(&player, Status::SlowFalling, -1, 0, true);
    owner
        .inventories
        .entry(player.id)
        .or_default()
        .set(0, plain(1, 4));
    ctx.life
        .hurt(GameMode::Survival, Damage::Fall, 21., &player);
    owner.publish_player(&server, &player, ctx);
    let mut ctx = player.context();
    assert!(!ctx.ready());
    assert!(!owner.drops.is_empty());
    assert!(owner.inventories[&player.id].get(0).is_none());
    assert!(ctx.life.death.is_none());
    player.outbox.drain();
    owner.tick_players(&server);
    assert!(player.outbox.is_empty());
    owner.respawn(&server, &player, &mut ctx);
    assert!(ctx.life.alive() && !ctx.ready());
    assert_eq!(ctx.life.xp, Experience::default());
    assert!(!ctx.life.slow_falling());
    assert_eq!(ctx.position, ctx.spawn);
    assert_eq!(ctx.pending_teleport, Some(2));
    assert!(!ctx.player_loaded);
    player.outbox.drain();
    owner.respawn(&server, &player, &mut ctx);
    assert!(player.outbox.is_empty());
    player.publish_context(ctx);
    player.publish_delivery(0, &[(1, 0)].into());
    assert!(player.context().loaded.is_empty());
}
