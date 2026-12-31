use super::*;
use crate::blocks::drops::native::{floor, item, oracle, VERSIONS};
use bcore_worldgen::loot::LootEngine;
use serde_json::{json, Value};

fn state(drop: &Drop) -> Value {
    json!([
        drop.alive(),
        drop.stack.count(),
        drop.entity.age,
        drop.delay
    ])
}

#[test]
fn merge_uses_item_limits_and_the_native_tie_breaker() {
    let rows = oracle()["rules"]["merge"].as_array().unwrap();
    assert_eq!(rows.len(), 52);
    let mut merged = 0;
    for row in rows {
        let mut a = item(row[0].as_str().unwrap(), row[1].as_i64().unwrap() as i32);
        let mut b = item(row[2].as_str().unwrap(), row[3].as_i64().unwrap() as i32);
        a.entity.age = 205;
        a.delay = 8;
        b.entity.age = 130;
        b.delay = 32;
        assert_eq!(row[4], a.can_merge());
        assert_eq!(row[5], b.can_merge());
        let success = a.can_merge() && b.can_merge() && a.merge(&mut b);
        assert_eq!(row[6], success, "{row}");
        merged += usize::from(success);
        assert_eq!(row[7], state(&a), "{row}");
        assert_eq!(row[8], state(&b), "{row}");
    }
    assert_eq!(merged, 22);
}

#[test]
fn delay_then_search_then_age_including_the_last_tick_before_despawn() {
    let cases = oracle()["rules"]["tick_merge"].as_array().unwrap();
    assert_eq!(cases.len(), 18);
    for v in VERSIONS {
        for case in cases {
            let mut a = item("bread", case[0].as_i64().unwrap() as i32);
            a.entity.age = case[1].as_i64().unwrap() as i16;
            a.delay = 8;
            a.ticks = 39;
            let mut b = item("bread", 3);
            b.entity.age = 130;
            b.delay = 2;
            let mut drops = Drops {
                items: vec![a, b],
                ..Default::default()
            };
            let searched = drops.tick_one(0, v, floor("stone"));
            assert_eq!(case[2], u8::from(searched));
            assert_eq!(case[3], state(&drops.items[0]), "{case}");
            assert_eq!(case[4], state(&drops.items[1]), "{case}");
        }
    }
}

#[test]
fn strict_search_bounds_include_cross_chunk_neighbours_but_exclude_touching_faces() {
    let rules = &oracle()["rules"];
    let mut a = item("bread", 7);
    let query = a.body().inflated(0.5, 0.);
    let bounds: crate::blocks::collision::Aabb =
        serde_json::from_value(rules["search"].clone()).unwrap();
    assert_eq!(bounds, query);
    a.entity.age = 51;
    a.delay = 2;
    let mut b = item("bread", 3);
    b.entity.age = 239;
    b.delay = 6;
    b.entity.position.x = 0.25;
    assert!(!query.intersects_entity(b.body()));
    b.entity.position.x -= 1.0e-9;
    assert!(query.intersects_entity(b.body()));
    b.entity.position.y += 0.25;
    assert!(!query.intersects_entity(b.body()));
    b.entity.position.y -= 1.0e-9;
    assert!(query.intersects_entity(b.body()));
    assert!(a.merge(&mut b));
    assert_eq!(rules["neighbors"], json!([state(&a), state(&b)]));
}

#[test]
fn unequal_component_patches_and_owners_keep_both_identities() {
    let mut a = item("ominous_bottle", 2);
    let mut b = item("ominous_bottle", 1);
    assert!(a.can_merge() && b.can_merge());
    b.entity.owner = Some([7; 16]);
    assert!(!a.merge(&mut b));
    b.entity.owner = None;
    b.stack = LootEngine::vanilla().unwrap().item_stack_from_json(&json!({
        "id":"minecraft:ominous_bottle", "count":1, "components":{"minecraft:ominous_bottle_amplifier":3}
    })).unwrap().unwrap();
    assert!(!a.merge(&mut b));
    assert_eq!((a.stack.count(), b.stack.count()), (2, 1));
    a.stack = b.stack.with_count(2);
    let uuid = a.uuid;
    assert!(a.merge(&mut b));
    assert_eq!(a.uuid, uuid);
    assert_eq!(
        a.stack.persistent_patch()["minecraft:ominous_bottle_amplifier"],
        3
    );
    assert_eq!((a.stack.count(), b.stack.count()), (3, 0));
}
