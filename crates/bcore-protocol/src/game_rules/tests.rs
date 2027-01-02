use std::sync::OnceLock;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::*;
use crate::blocks::{BlockOwner, GameAction, WorldCommand};
use crate::chunk_store::ChunkStoreVersion;
use crate::command::{execute, CommandContext, Effect};
use crate::gameplay::{Difficulty, WorldClock};
use crate::packet::read_frame;
use crate::protocol_26_3::translate_outbound_play_packet_26_2_to_26_3;
use crate::shared::ServerState;
use crate::world_state::World;

mod storage;

#[test]
fn weather_feedback_reaches_only_the_sender_and_other_operators_when_enabled() {
    for version in VERSIONS {
        let server = ServerState::with_world(World::in_memory_version(73, version));
        let sender = server.join("Builder", [1; 16]);
        let admin = server.join("Admin", [2; 16]);
        let guest = server.join("Guest", [3; 16]);
        server.add_op("Builder");
        server.add_op("Admin");
        for enabled in [true, false] {
            let args = format!("send_command_feedback {enabled}");
            server.apply_rule(None, RuleCommand::parse(&args).unwrap());
            for player in [&sender, &admin, &guest] {
                player.outbox.drain();
            }
            let weather = WeatherCommand::parse("rain 2d").unwrap();
            server.apply_weather(Some(sender.id), weather);
            assert!(guest.outbox.is_empty());
            if enabled {
                assert_eq!(
                    sender.outbox.drain(),
                    command::weather_packet(weather.key())
                );
                assert_eq!(
                    admin.outbox.drain(),
                    command::weather_notice("Builder", weather.key())
                );
            } else {
                assert!(sender.outbox.is_empty() && admin.outbox.is_empty());
            }
        }
    }
}

pub(crate) const VERSIONS: [ChunkStoreVersion; 2] =
    [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3];

pub(crate) fn capture() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let bytes = include_bytes!("../../data/game_rules_26_3.json");
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            "85b483155cf7532b0c13c8bfacf7dc4540ecb3ff84e91b927c153fa87aa62f92"
        );
        let data: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["schema"], "bcore.game-rules.v1");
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

pub(crate) fn check_packet(version: ChunkStoreVersion, key: &str, frame: &[u8]) {
    let row = &capture()[version.minecraft()]["packets"][key];
    let mut input = frame;
    let (id, body) = read_frame(&mut input).unwrap();
    assert!(input.is_empty(), "{key}");
    let (id, body) = match version {
        ChunkStoreVersion::V26_2 => (id, body),
        ChunkStoreVersion::V26_3 => translate_outbound_play_packet_26_2_to_26_3(id, &body).unwrap(),
    };
    assert_eq!(row[1], id, "{key}");
    let text: String = body.iter().map(|n| format!("{n:02x}")).collect();
    assert_eq!(row[2], text, "{key}");
}

pub(crate) fn set(server: &ServerState, rule: Rule, enabled: bool) {
    let text = format!("{} {enabled}", rule.name());
    server.apply_rule(None, RuleCommand::parse(&text).unwrap());
}

#[test]
fn full_catalog_matches_native_names_defaults_return_values_and_bounds() {
    let catalog = capture()["rules"]["catalog"].as_object().unwrap();
    assert_eq!(catalog.len(), 58);
    assert_eq!(Rule::ALL.len(), catalog.len());
    let values = Values::default();
    for &rule in Rule::ALL {
        let result = values.get(rule);
        let row = match rule.spec() {
            Bool(v) => json!([rule.name(), v, result]),
            Int(v, min, max) => {
                for n in [
                    i64::from(min) - 1,
                    min.into(),
                    max.into(),
                    i64::from(max) + 1,
                ] {
                    let parsed = RuleCommand::parse(&format!("{} {n}", rule.key()));
                    assert_eq!(
                        parsed.is_ok(),
                        (i64::from(min)..=i64::from(max)).contains(&n)
                    );
                }
                json!([rule.name(), v, result, min, max])
            }
        };
        assert_eq!(catalog[rule.key()], row);
        for name in [rule.name(), rule.key()] {
            assert_eq!(RuleCommand::parse(name).unwrap().rule, rule);
        }
    }
}

fn context(version: ChunkStoreVersion) -> CommandContext<'static> {
    CommandContext {
        sender_name: "Builder",
        version,
        online: &[],
        max_players: 20,
        seed: -42,
        is_console: false,
        is_op: true,
    }
}

#[test]
fn native_command_sequence_checks_previous_value_errors_and_localized_packets() {
    for version in VERSIONS {
        let rows = capture()[version.minecraft()]["commands"]
            .as_array()
            .unwrap();
        assert_eq!(rows.len(), 31);
        let mut values = Values::default();
        for (i, row) in rows.iter().enumerate() {
            let text = format!("gamerule {}", row[0].as_str().unwrap());
            let outcome = execute(&text, &context(version));
            let before = values;
            if row[1].is_number() || row[1] == "commands.gamerule.not_set" {
                let [Effect::GameRule(command)] = &outcome.effects[..] else {
                    panic!("{text}")
                };
                assert!(outcome.packets.is_empty());
                let reply = command.apply(version, &mut values);
                assert_eq!(reply.changed, before != values);
                if row[1].is_number() {
                    assert_eq!(row[1], reply.value);
                    assert_eq!(row[2][0][0], reply.key);
                } else {
                    assert_eq!(row[1], reply.key);
                }
                check_packet(version, &format!("command_{i}"), &reply.packet());
            } else {
                assert!(outcome.effects.is_empty(), "{text:?}");
                assert_eq!(outcome.packets.len(), 1);
            }
            assert_eq!(row[3], values.enabled(Rule::KeepInventory));
        }
    }
}

#[test]
fn join_flags_and_broadcasts_cover_changes_during_login() {
    for version in VERSIONS {
        let server = ServerState::with_world(World::in_memory_version(2, version));
        let a = server.join("A", [1; 16]);
        let b = server.join("B", [2; 16]);
        for rule in [
            Rule::ImmediateRespawn,
            Rule::ReducedDebugInfo,
            Rule::LimitedCrafting,
        ] {
            for enabled in [true, false] {
                let sent = server.login_rules();
                set(&server, rule, enabled);
                let key = format!("{}_{enabled}_0", rule.name().to_uppercase());
                let update = a.outbox.drain();
                check_packet(version, &key, &update);
                assert_eq!(b.outbox.drain(), update);
                let later = server.join("Later", [3; 16]);
                server.sync_login_rules(later.id, sent);
                let mut expected = update;
                expected.extend(server.clock_snapshot().encode());
                assert_eq!(later.outbox.drain(), expected);
                server.leave(later.id);
                set(&server, rule, enabled);
                assert!(a.outbox.is_empty() && b.outbox.is_empty());
            }
        }
    }
}

#[test]
fn pause_manual_time_and_resume_match_clock_manager_packets_without_pausing_game_time() {
    for version in VERSIONS {
        let server = ServerState::with_world(World::in_memory_version(-42, version));
        let player = server.join("Builder", [0; 16]);
        for i in 0..6 {
            match i {
                1 | 4 => set(&server, Rule::AdvanceTime, i == 4),
                2 | 5 => server.set_day_time(if i == 2 { 18000 } else { 6000 }),
                _ => {}
            }
            // The probe fixes PrimaryLevelData.gameTime independently at 17357.
            let compare = |key: &str, age: i64| {
                let mut frame = player.outbox.drain();
                assert_eq!(&frame[2..10], &age.to_be_bytes());
                frame[2..10].copy_from_slice(&17357_i64.to_be_bytes());
                check_packet(version, key, &frame);
            };
            if matches!(i, 1 | 2 | 4 | 5) {
                compare(&format!("clock_change_{i}_0"), i);
            }
            let clock = server.tick_clock();
            let expected = &capture()["rules"]["clocks"][i as usize];
            assert_eq!(expected[0][0], clock.end_time);
            assert_eq!(expected[1][0], clock.overworld_time);
            assert_eq!(clock.game_time, i + 1);
            compare(&format!("clock_{i}"), i + 1);
        }
    }
}

#[test]
fn queued_console_and_player_rules_recheck_ownership_and_permissions_at_execution() {
    for version in VERSIONS {
        let server = ServerState::with_world(World::in_memory_version(1, version));
        let mut owner = BlockOwner::new(&server).unwrap();
        let rule = |s| WorldCommand::Rule(RuleCommand::parse(s).unwrap());
        server.blocks.console(rule("advance_time false")).unwrap();
        server
            .blocks
            .console(WorldCommand::SetDayTime(18000))
            .unwrap();
        server
            .blocks
            .console(WorldCommand::Difficulty(Difficulty::Hard.into()))
            .unwrap();
        assert_eq!(server.clock_snapshot(), WorldClock::default());
        owner.tick(&server).unwrap();
        assert_eq!(server.tick_clock().overworld_time, 18000);
        assert_eq!(server.difficulty(), Difficulty::Hard);
        let a = server.join("A", [0; 16]);
        server.add_op("A");
        let submit = || {
            server
                .blocks
                .submit(&server, &a, GameAction::World(rule("advance_time true")))
                .unwrap()
        };
        let done = submit();
        server.remove_op("A");
        a.outbox.drain();
        owner.tick(&server).unwrap();
        done.recv().unwrap().unwrap();
        assert!(!server.rule(Rule::AdvanceTime));
        assert!(!a.outbox.is_empty());
        server.add_op("A");
        let pending = submit();
        server.leave(a.id);
        server.join("A", [0; 16]);
        owner.tick(&server).unwrap();
        assert!(pending.recv().unwrap().is_err());
        assert!(!server.rule(Rule::AdvanceTime));
        owner.finish(&server).unwrap();
    }
}

#[test]
fn completed_save_only_retires_the_submitted_revision_and_clock_age() {
    let server = ServerState::default();
    let settings = server.world().settings();
    assert!(settings.snapshot(true).is_none());
    for _ in 0..199 {
        server.tick_clock();
    }
    assert!(settings.snapshot(false).is_none());
    server.tick_clock();
    let first = settings.snapshot(false).unwrap();
    set(&server, Rule::KeepInventory, true);
    settings.saved(&first);
    let second = settings.snapshot(false).unwrap();
    assert!(second.values.enabled(Rule::KeepInventory));
    server.tick_clock();
    settings.saved(&second);
    assert!(settings.snapshot(false).is_none());
    assert_eq!(settings.snapshot(true).unwrap().clock.game_time, 201);
    assert!(!ServerState::default().rule(Rule::KeepInventory));
}
