use super::*;
use crate::blocks::collision::ENVIRONMENT;
use crate::blocks::contact::Hazard;
use crate::gameplay::Difficulty;
use crate::packet::read_frame;
use crate::protocol::ProtocolVersion;
use crate::protocol_26_3::translate_outbound_play_packet_26_2_to_26_3;
use crate::shared::ServerState;
use serde_json::{from_value, Value};

fn fixture() -> Value {
    serde_json::from_slice(ENVIRONMENT).unwrap()
}

#[test]
fn environmental_metadata_events_damage_kinds_and_exhaustion_match_native_frames() {
    let data = fixture();
    let frames = |name: &str, frame: Vec<u8>| {
        let before = read_frame(&mut frame.as_slice()).unwrap();
        let after = translate_outbound_play_packet_26_2_to_26_3(before.0, &before.1).unwrap();
        for (v, (id, body)) in [
            (ProtocolVersion::V26_2, before),
            (ProtocolVersion::V26_3, after),
        ] {
            let row = &data[v.minecraft()]["packets"][name];
            assert_eq!(row[1], id, "{name}");
            let hex = body.iter().map(|b| format!("{b:02x}")).collect::<String>();
            assert_eq!(row[2], hex, "{name}");
        }
    };
    for (name, kind) in [
        ("cactus", Damage::Cactus),
        ("campfire", Damage::Campfire),
        ("drown", Damage::Drown),
        ("freeze", Damage::Freeze),
        ("hotFloor", Damage::HotFloor),
        ("inFire", Damage::InFire),
        ("inWall", Damage::InWall),
        ("lava", Damage::Lava),
        ("onFire", Damage::OnFire),
        ("sweetBerryBush", Damage::SweetBerryBush),
    ] {
        let expected: (f32, bool) = from_value(data["rules"]["damage"][name].clone()).unwrap();
        assert_eq!((kind.exhaustion(), kind.is_fire()), expected, "{name}");
        frames(name, wire::damage(kind));
    }
    frames("DROWN_PARTICLES", wire::entity_event(67));
    for tick in [0, 139, 140] {
        frames(&format!("frozen_{tick}"), wire::frozen(tick));
    }
}

#[test]
fn native_air_freeze_and_ignition_timers_include_boundaries_and_seeded_draws() {
    let rules = &fixture()["rules"]["timers"];
    assert_eq!(rules["max_air"], MAX_AIR);
    assert_eq!(rules["freeze_limit"], FREEZE_LIMIT);
    assert_eq!(rules["fire_immunity"], FIRE_IMMUNITY);
    let mut rng = LegacyRandom::new(42);
    for row in rules["breathing"].as_array().unwrap() {
        let (start, lower, hurt, higher): (i32, i32, bool, i32) = from_value(row.clone()).unwrap();
        let mut env = Exposure {
            air: start,
            ..Default::default()
        };
        assert_eq!(env.breathe(true, false), hurt);
        assert_eq!(env.air, if hurt { 0 } else { lower });
        env.air = start;
        assert!(!env.breathe(false, false));
        assert_eq!(env.air, higher);
    }
    for row in rules["freeze"].as_array().unwrap() {
        let (start, ticks, full): (u8, u8, bool) = from_value(row.clone()).unwrap();
        let mut env = Exposure {
            frozen: start,
            ..Default::default()
        };
        env.temperatures(
            &[Touches {
                snow: true,
                ..Default::default()
            }],
            GameMode::Survival,
            &mut rng,
        );
        assert_eq!((env.frozen, env.frozen == FREEZE_LIMIT), (ticks, full));
        env.temperatures(&[], GameMode::Survival, &mut rng);
        assert_eq!(env.frozen, ticks.saturating_sub(2));
    }
    for row in rules["fire"].as_array().unwrap() {
        let [start, fire, lava]: [i32; 3] = from_value(row.clone()).unwrap();
        let mut env = Exposure {
            fire: start,
            ..Default::default()
        };
        env.ignite(&mut rng);
        assert_eq!(env.fire, fire, "{start}");
        env.fire = start;
        env.lava_ignite();
        assert_eq!(env.fire, lava);
    }
}

#[test]
fn native_cactus_lit_campfires_fire_lava_magma_and_moving_bush_damage() {
    let player = ServerState::default().join("Test", [1; 16]);
    let data = &fixture()["rules"]["contact"];
    let lost = |hit| {
        let mut life = Life::default();
        life.contact_damage(GameMode::Survival, &player, hit);
        20. - life.vitals.health
    };
    for name in [
        "CACTUS",
        "CAMPFIRE",
        "CAMPFIRE_OFF",
        "SOUL_CAMPFIRE",
        "SOUL_CAMPFIRE_OFF",
        "FIRE",
        "SOUL_FIRE",
        "LAVA",
    ] {
        let key = format!(
            "minecraft:{}",
            name.trim_end_matches("_OFF").to_ascii_lowercase()
        );
        for states in [
            &bcore_registry::vanilla().states,
            &bcore_registry::vanilla_26_3().states,
        ] {
            let state = states
                .iter()
                .find(|s| {
                    s.name == key
                        && if name.ends_with("_OFF") {
                            s.properties["lit"] == "false"
                        } else {
                            s.default
                        }
                })
                .unwrap();
            let mut hit = Touches::default();
            hit.block(Hazard::from_state(state), false);
            hit.lava = name == "LAVA";
            assert_eq!(data[name], lost(hit), "{key}");
        }
    }
    for shift in [false, true] {
        let mut life = Life::default();
        life.step_on_magma(GameMode::Survival, &player, shift);
        assert_eq!(data[format!("MAGMA_{shift}")], 20. - life.vitals.health);
    }
    let bushes = data["bushes"].as_array().unwrap();
    assert_eq!(bushes.len(), 20);
    for row in bushes {
        let (age, dx, damage): (u8, f64, f32) = from_value(row.clone()).unwrap();
        let bush = bcore_registry::vanilla()
            .states
            .iter()
            .find(|s| {
                s.name == "minecraft:sweet_berry_bush" && s.properties["age"] == age.to_string()
            })
            .unwrap();
        let mut hit = Touches::default();
        hit.block(
            Hazard::from_state(bush),
            Touches::moving_in_bush([dx, 0.5, 0.]),
        );
        assert_eq!(lost(hit), damage, "{row}");
    }
}

#[test]
fn drowning_repeats_after_twenty_ticks_and_breathing_effects_have_distinct_recovery() {
    let player = ServerState::default().join("Test", [1; 16]);
    let mut life = Life::default();
    let mode = GameMode::Survival;
    let deep = Contact {
        submerged: true,
        ..Default::default()
    };
    life.vitals.food = 15;
    for tick in 1..=340 {
        life.breathe(deep, mode, &player);
        life.tick(mode, Difficulty::Normal, &player);
        match tick {
            300 => assert_eq!(life.environment.air, 0),
            319 => assert_eq!(life.environment.air, -19),
            320 | 340 => assert_eq!(life.environment.air, 0),
            _ => {}
        }
        assert_eq!(
            life.vitals.health,
            if tick < 320 {
                20.
            } else if tick < 340 {
                18.
            } else {
                16.
            }
        );
    }
    assert_eq!(
        player.outbox.drain(),
        [
            wire::entity_event(67),
            wire::damage(Damage::Drown),
            wire::hurt()
        ]
        .concat()
        .repeat(2)
    );
    life.breathe(
        Contact {
            bubbles: true,
            ..deep
        },
        mode,
        &player,
    );
    assert_eq!(life.environment.air, 4);
    life.effects
        .give(&player, Status::BreathOfTheNautilus, -1, 0, false);
    life.breathe(deep, mode, &player);
    assert_eq!(life.environment.air, 4);
    life.effects
        .give(&player, Status::WaterBreathing, -1, 0, false);
    life.breathe(deep, mode, &player);
    assert_eq!(life.environment.air, 8);
    life.effects.clear(&player, None);
    life.breathe(deep, GameMode::Creative, &player);
    assert_eq!(life.environment.air, 12);
    for _ in 0..100 {
        life.breathe(Contact::default(), mode, &player);
    }
    assert_eq!(life.environment.air, MAX_AIR);
}

#[test]
fn ignition_delay_burning_extinguishing_freezing_cooldown_and_resistance() {
    let player = ServerState::default().join("Test", [1; 16]);
    let mut life = Life::default();
    let mode = GameMode::Survival;
    let mut rng = LegacyRandom::new(42);
    let fire = Touches {
        fire: 1,
        ..Default::default()
    };
    let lava = Touches {
        lava: true,
        ..Default::default()
    };
    let water = Touches {
        water: true,
        ..Default::default()
    };
    let snow = Touches {
        snow: true,
        ..Default::default()
    };
    let mut exposure = Exposure::default();
    let initial_state = rng.state();
    for tick in 1..20 {
        exposure.temperatures(&[fire], mode, &mut rng);
        assert_eq!(exposure.fire, -20 + tick);
    }
    exposure.temperatures(&[fire], mode, &mut rng);
    assert_eq!(exposure.fire, 160);
    assert_eq!(initial_state, rng.state());
    exposure.temperatures(&[water], mode, &mut rng);
    assert_eq!(exposure.fire, -20);
    exposure.temperatures(&[lava], mode, &mut rng);
    assert_eq!(exposure.fire, 300);
    exposure.temperatures(&[snow], mode, &mut rng);
    assert_eq!((exposure.fire, exposure.frozen), (-20, 1));
    life.effects
        .give(&player, Status::FireResistance, -1, 0, true);
    for kind in [
        Damage::Lava,
        Damage::InFire,
        Damage::OnFire,
        Damage::HotFloor,
        Damage::Campfire,
    ] {
        life.hurt(mode, kind, 10., &player);
    }
    assert_eq!(
        (life.vitals.health, life.vitals.exhaustion, life.cooldown),
        (20., 0., 0)
    );
    life.vitals.food = 15;
    for tick in 1..=200 {
        life.environment.temperatures(&[snow], mode, &mut rng);
        life.freeze_damage(mode, &player);
        life.tick(mode, Difficulty::Normal, &player);
        assert_eq!(
            life.vitals.health,
            if tick < 160 {
                20.
            } else if tick < 200 {
                19.
            } else {
                18.
            },
            "tick {tick}"
        );
    }
    life.environment.temperatures(&[fire], mode, &mut rng);
    assert_eq!(life.environment.frozen, 0);
    life.hurt(mode, Damage::Cactus, 2., &player);
    assert_eq!(life.vitals.exhaustion, 0.1);
}

#[test]
fn simultaneous_and_successive_thermal_contacts_match_native_collector() {
    let data = fixture();
    let rows = data["rules"]["crossings"].as_array().unwrap();
    assert_eq!(rows.len(), 96);
    let get = |name: &str| {
        let mut hit = Touches::default();
        match name {
            "LAVA" => hit.lava = true,
            "WATER" => hit.water = true,
            "FIRE" => hit.fire = 1,
            "POWDER_SNOW" => hit.snow = true,
            _ => panic!("{name}"),
        }
        hit
    };
    let player = ServerState::default().join("Test", [1; 16]);
    for row in rows {
        let (a, b, step, start, fire, frozen, damage): (String, String, u8, i32, i32, u8, f32) =
            from_value(row.clone()).unwrap();
        let mut env = Exposure {
            fire: start,
            frozen: 12,
            ..Default::default()
        };
        let mut rng = LegacyRandom::new(42);
        let (mut first, second) = (get(&a), get(&b));
        let mut requests = 0.;
        for hit in [first, second] {
            let mut life = Life::default();
            life.contact_damage(GameMode::Survival, &player, hit);
            requests += 20. - life.vitals.health;
        }
        if step == 0 {
            first.include(second);
            env.apply_step(first, &mut rng);
        } else {
            env.apply_step(first, &mut rng);
            env.apply_step(second, &mut rng);
        }
        assert_eq!(
            (env.fire, env.frozen, requests),
            (fire, frozen, damage),
            "{row}"
        );
    }
}

#[test]
fn incomplete_delivery_cannot_advance_exposure_or_trigger_generation() {
    let server = ServerState::default();
    let player = server.join("Test", [1; 16]);
    let mut ctx = player.context();
    ctx.player_loaded = true;
    ctx.position = [15.95, 66., 0.5];
    ctx.life.environment = Exposure {
        air: 3,
        fire: 60,
        frozen: 12,
        flags: 1,
    };
    let mut rng = LegacyRandom::new(42);
    for chunks in [vec![], vec![(0, 0)], vec![(0, 0), (1, 0)]] {
        ctx.loaded = std::sync::Arc::new(chunks.into_iter().collect());
        ctx.tick_environment(&server.world().blocks(), &player, &mut rng);
        let env = ctx.life.environment;
        assert_eq!((env.air, env.fire, env.frozen, env.flags), (3, 60, 12, 1));
        assert!(player.outbox.is_empty());
    }
    for x in 0..=1 {
        assert!(server.world().generation_progress(x, 0).unwrap().is_none());
    }
}
