use std::io::Cursor;
use std::sync::OnceLock;

use bcore_worldgen::block_predicate::catalog;
use bcore_worldgen::loot::LootEngine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::*;
use crate::blocks::drops::native::{item, VERSIONS};
use crate::blocks::drops::Drops;
use crate::entity;
use crate::packet::read_frame;
use crate::protocol_26_3::translate_outbound_play_packet_26_2_to_26_3;

fn oracle() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let bytes = include_bytes!("../../../../data/item_damage_26_3.json");
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            "1044ddfe92c317156982ca167b53100891a0d4042ba9d44076d60f2fb2a1e4cf"
        );
        let data: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["schema"], "bcore.item-damage.v1");
        assert_eq!(data["repeat_matches"], true);
        assert_eq!(
            data["26.2"]["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256
        );
        assert_eq!(
            data["26.3"]["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256_26_3
        );
        assert_eq!(data["rules"]["health"], MAX_HEALTH);
        assert_eq!(data["rules"]["immunity_ticks"], 0);
        assert_eq!(data["rules"]["freeze_limit"], FREEZE_LIMIT);
        data
    })
}

fn rows(name: &str, count: usize) -> &'static [Value] {
    let rows = oracle()["rules"][name].as_array().unwrap();
    assert_eq!(rows.len(), count);
    rows
}

fn sample(name: &Value, count: i32, hp: i16, fire: i16) -> Drop {
    let mut d = item(name.as_str().unwrap(), count);
    d.entity.position = Position {
        x: 8.5,
        y: 65.25,
        z: 2.5,
    };
    d.entity.id = 513;
    d.entity.age = 7;
    d.motion = [0.; 3];
    d.condition.health = hp;
    d.condition.fire = fire;
    d
}

fn strip(a: &str, b: &str, ground: &str) -> impl Fn(BlockPos) -> Option<u32> + Copy {
    let [left, right, support] =
        [a, b, ground].map(|name| catalog().default_state(&name.to_ascii_lowercase()).unwrap());
    move |p| {
        Some(match p.y {
            ..=64 => support,
            65 if (0..8).contains(&p.x) => left,
            65 if (8..16).contains(&p.x) => right,
            _ => bcore_registry::block_state::AIR,
        })
    }
}

fn state(d: &Drop, hp: i16) -> Value {
    let c = d.condition;
    json!([
        c.health,
        c.fire,
        u8::from(d.burning),
        d.alive(),
        d.entity.age,
        d.delay,
        d.stack.count(),
        c.health != hp,
        c.frozen
    ])
}

fn sounds(d: &Drop) -> Value {
    let mut rows = vec!["GENERIC_BURN"; d.sounds.burns.into()];
    if d.sounds.extinguish {
        rows.push("GENERIC_EXTINGUISH_FIRE");
    }
    json!(rows)
}

#[test]
fn both_registries_match_resistance_on_every_supported_stack() {
    for (version, registry) in VERSIONS
        .into_iter()
        .zip([bcore_registry::vanilla(), bcore_registry::vanilla_26_3()])
    {
        let engine = LootEngine::vanilla_for(version.worldgen()).unwrap();
        let observed = &oracle()[version.minecraft()]["defaults"];
        assert_eq!(observed["items"], registry.registries["ITEM"].len() - 1);
        let mut fire = Vec::new();
        let mut explosion = Vec::new();
        for row in &registry.registries["ITEM"][1..] {
            let stack = engine.item_stack(&row.key, 1).unwrap();
            if resistant(&stack, FIRE) {
                fire.push(&row.key);
            }
            if resistant(&stack, "#minecraft:is_explosion") {
                explosion.push(&row.key);
            }
        }
        fire.sort();
        explosion.sort();
        assert_eq!(fire.len(), 16);
        assert_eq!(observed["fire_immune"], json!(fire));
        assert_eq!(observed["explosion_resistant"], json!(explosion));
    }
}

#[test]
fn direct_hits_match_health_removal_and_velocity_sync() {
    for row in rows("damage", 105) {
        let mut d = sample(&row[0], 3, 5, 0);
        let tag = match row[1].as_str().unwrap() {
            "inFire" | "onFire" | "lava" | "campfire" | "hotFloor" => Some(FIRE),
            "explosion" => Some("#minecraft:is_explosion"),
            "cactus" => None,
            source => panic!("unknown {source}"),
        };
        let accepted = d.hurt(tag, row[2].as_i64().unwrap() as i16);
        assert_eq!(row[3], accepted, "{row}");
        assert_eq!(row[4], d.condition.health, "{row}");
        assert_eq!(row[5], d.alive(), "{row}");
        assert_eq!(row[6], d.condition.health != 5, "{row}");
    }
}

#[test]
fn contact_groups_keep_per_block_damage_and_collector_order() {
    let contact = |name: &Value| match name.as_str().unwrap() {
        "CACTUS" => Contact::Cactus,
        "FIRE" => Contact::Fire(1),
        "SOUL_FIRE" => Contact::Fire(2),
        "LAVA" => Contact::Lava,
        "WATER" => Contact::Water,
        "POWDER_SNOW" => Contact::Snow,
        other => panic!("unknown {other}"),
    };
    for row in rows("crossings", 288) {
        let mut d = sample(&row[0], 3, 5, row[4].as_i64().unwrap() as i16);
        let mut contacts = Contacts::default();
        let hits = [(0., contact(&row[1])), (0., contact(&row[2]))];
        for group in hits.chunks(if row[3] == 0 { 2 } else { 1 }) {
            contacts.collect(group);
        }
        d.effects(contacts);
        assert_eq!(row[5], d.condition.health, "{row}");
        assert_eq!(row[6], d.condition.fire, "{row}");
        assert_eq!(row[7], d.alive(), "{row}");
        assert_eq!(row[8], d.condition.frozen, "{row}");
    }
}

#[test]
fn burning_before_contact_observes_first_tick_lava_and_delayed_flags() {
    for v in VERSIONS {
        for row in rows("timers", 252) {
            let mut d = sample(&row[0], 3, 5, row[2].as_i64().unwrap() as i16);
            let block = row[1].as_str().unwrap();
            d.advance(v, strip(block, block, "STONE"));
            d.entity.age += 1;
            assert_eq!(row[3], state(&d, 5), "{v:?} {row}");
            assert_eq!(row[4], sounds(&d), "{v:?} {row}");
        }
    }
}

#[test]
fn native_paths_match_contacts_freezing_search_and_motion_until_discard() {
    for v in VERSIONS {
        let mut ticks = 0;
        for (index, path) in rows("paths", 60).iter().enumerate() {
            let mut d = sample(&path["item"], 3, 5, path["fire"].as_i64().unwrap() as i16);
            d.entity.id = path["id"].as_i64().unwrap() as i32;
            d.entity.position.x = path["x"].as_f64().unwrap();
            d.entity.position.y = path["y"].as_f64().unwrap();
            d.motion = [
                path["vx"].as_f64().unwrap(),
                path["vy"].as_f64().unwrap(),
                0.,
            ];
            d.grounded = path["grounded"].as_bool().unwrap();
            let block = strip(
                path["left"].as_str().unwrap(),
                path["right"].as_str().unwrap(),
                path["support"].as_str().unwrap(),
            );
            for (step, row) in path["ticks"].as_array().unwrap().iter().enumerate() {
                let case = format!("{v:?} path {index}, step {}", step + 1);
                let hp = d.condition.health;
                let search = d.advance(v, block);
                d.entity.age += 1;
                assert_eq!(row[0], state(&d, hp), "{case}");
                assert_eq!(row[1], sounds(&d), "{case}");
                assert_eq!(row[2], u8::from(search), "{case}");
                let p = d.entity.position;
                let [dx, dy, dz] = d.motion;
                let pose = &row[3];
                assert_eq!(pose[6], d.grounded, "{case}");
                for (i, value) in [p.x, p.y, p.z, dx, dy, dz, 0., d.fall]
                    .into_iter()
                    .enumerate()
                {
                    if i != 6 {
                        assert!(
                            (pose[i].as_f64().unwrap() - value).abs() <= 1e-12,
                            "{case}: component {i}, {value} vs {pose}"
                        );
                    }
                }
                ticks += 1;
            }
        }
        assert_eq!(ticks, 903);
    }
}

#[test]
fn lethal_damage_prevents_search_and_a_merged_stack_keeps_the_survivors_timers() {
    for v in VERSIONS {
        let mut searches = 0;
        for row in rows("merging", 72) {
            let hp = row[2].as_i64().unwrap() as i16;
            let mut a = sample(
                &json!("bread"),
                row[1].as_i64().unwrap() as i32,
                hp,
                row[3].as_i64().unwrap() as i16,
            );
            let mut b = sample(&json!("bread"), 3, 3, 13);
            a.ticks = 39;
            a.delay = 1;
            b.delay = 0;
            b.entity.id = 514;
            let mut drops = Drops {
                items: vec![a, b],
                ..Default::default()
            };
            let block = row[0].as_str().unwrap();
            let search = drops.tick_one(0, v, strip(block, block, "STONE"));
            searches += usize::from(search);
            assert_eq!(row[4], u8::from(search), "{v:?} {row}");
            assert_eq!(row[5], state(&drops.items[0], hp), "{v:?} {row}");
            assert_eq!(row[6], state(&drops.items[1], 3), "{v:?} {row}");
        }
        assert_eq!(searches, 33);
    }
}

#[test]
fn native_flags_motion_and_environment_sounds_match_both_wire_versions() {
    let check = |name: &str, frame: Vec<u8>| {
        let old = read_frame(&mut Cursor::new(frame)).unwrap();
        let new = translate_outbound_play_packet_26_2_to_26_3(old.0, &old.1).unwrap();
        for (version, (id, body)) in [("26.2", old), ("26.3", new)] {
            let row = &oracle()[version]["packets"][name];
            assert_eq!(row[1], id, "{version} {name}");
            let hex = body.iter().map(|b| format!("{b:02x}")).collect::<String>();
            assert_eq!(row[2], hex, "{version} {name}");
        }
    };
    let mut d = sample(&json!("bread"), 3, 5, 12);
    d.burning = true;
    check("pair", d.metadata());
    check("ignite", d.metadata_changes(true, false, false));
    d.burning = false;
    check("clear", d.metadata_changes(true, false, false));
    for n in [1, 140, 0] {
        d.condition.frozen = n;
        check(
            &format!("frozen_{n}"),
            d.metadata_changes(false, true, false),
        );
    }
    for (i, x) in [0., 0.00001, 0.125, -0.51, 1., 3.125]
        .into_iter()
        .enumerate()
    {
        check(
            &format!("motion_{i}"),
            entity::encode_entity_motion(513, [x, -0.5 * x, 0.25 * x]),
        );
    }
    let center = [-8.35, 65.25, 2.5];
    check("GENERIC_BURN", Sound::Burn.packet(center, 2.1, -42));
    check(
        "GENERIC_EXTINGUISH_FIRE",
        Sound::Extinguish.packet(center, 1.6, -42),
    );
}
