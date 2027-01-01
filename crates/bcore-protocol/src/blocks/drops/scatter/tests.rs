use super::*;
use bcore_registry::item;
use bcore_worldgen::loot::LootEngine;
use serde_json::{json, Value};

const POS: BlockPos = BlockPos::new(-17, 65, 32);

fn capture() -> Value {
    serde_json::from_slice(include_bytes!(
        "../../../../../bcore-worldgen/tests/data/chest_edit_26_3.json"
    ))
    .unwrap()
}

fn slots() -> ChestSlots {
    let mut slots = ChestSlots::default();
    slots[0] = stack::plain(item::BREAD, 64);
    slots[2] = stack::plain(item::EGG, 16);
    slots[5] = LootEngine::vanilla()
        .unwrap()
        .item_stack_from_json(&json!({
            "id": "minecraft:iron_pickaxe", "count":1, "components":{"minecraft:damage":41}
        }))
        .unwrap();
    slots[26] = stack::plain(item::STONE, 31);
    slots
}

fn check_position(pos: Position, expected: &[Value]) {
    for (coordinate, value) in [pos.x, pos.y, pos.z].into_iter().zip(expected) {
        assert!((coordinate - value.as_f64().unwrap()).abs() < 1e-12);
    }
}

#[test]
fn native_removal_includes_empty_slot_draws_item_splits_damage_and_rng_continuation() {
    let data = capture();
    let rows = data["rules"]["removals"].as_array().unwrap();
    assert_eq!(rows.len(), 20);
    let mut checked = 0;
    for row in rows {
        let mut drops = Drops::default();
        drops.scatter.level = LegacyRandom::new(row[1].as_str().unwrap().parse().unwrap());
        let slots = if row[2] == true {
            slots()
        } else {
            ChestSlots::default()
        };
        let expected = row[3].as_array().unwrap();
        let batch = drops.prepare_chest(POS, &slots, None, true).unwrap();
        drops.commit_chest(batch);
        assert_eq!(drops.scatter.level.next_long().to_string(), row[4]);
        assert_eq!(drops.items.len(), expected.len());
        for (drop, example) in drops.items.iter().zip(expected) {
            let entry = example.as_array().unwrap();
            assert_eq!(entry[0], drop.stack.id());
            assert_eq!(entry[1], drop.stack.count());
            assert_eq!(
                entry[2],
                drop.stack
                    .component("minecraft:damage")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            );
            check_position(drop.entity.position, &entry[3..6]);
            for (v, component) in drop.motion.into_iter().zip(&entry[6..9]) {
                assert!((v - component.as_f64().unwrap()).abs() < 1e-12);
            }
            assert_eq!(entry[9], drop.entity.age);
            assert_eq!(entry[10], drop.delay);
            checked += 1;
        }
    }
    assert_eq!(checked, 86);
}

#[test]
fn block_reward_samples_have_a_separate_velocity_source_and_ten_tick_delay() {
    let data = capture();
    let rows = data["rules"]["rewards"].as_array().unwrap();
    assert_eq!(rows.len(), 10);
    for row in rows {
        let mut drops = Drops::default();
        drops.scatter.level = LegacyRandom::new(row[1].as_str().unwrap().parse().unwrap());
        let id = if row[0] == "CHEST" {
            item::CHEST
        } else {
            item::TRAPPED_CHEST
        };
        drops.mined(POS, id, true);
        let drop = &drops.items[0];
        check_position(drop.entity.position, row[2].as_array().unwrap());
        assert_eq!(drop.motion[1], row[3].as_f64().unwrap());
        assert!(drop.motion[0].abs() <= 0.1 && drop.motion[2].abs() <= 0.1);
        assert_eq!(row[4], drop.delay);
        assert_eq!(row[5], drops.scatter.level.next_long().to_string());
    }
}

#[test]
fn block_drops_preserves_container_splits_capacity_and_level_random() {
    let rules = &crate::game_rules::tests::capture()["rules"];
    for version in crate::game_rules::tests::VERSIONS {
        let fresh = || {
            let mut scatter = Scatter::new(0, version);
            scatter.level = LegacyRandom::new(42);
            Drops {
                scatter,
                ..Default::default()
            }
        };
        for row in rules["block_drops"].as_array().unwrap() {
            if row[1] == true {
                continue; // Single-slot Containers.dropItemStack, covered below via full removal.
            }
            let mut drops = fresh();
            drops.mined(POS, item::BREAD, row[0].as_bool().unwrap());
            assert_eq!(row[2], drops.items.len());
            assert_eq!(row[4], drops.scatter.level.next_long().to_string());
        }
        let mut slots = ChestSlots::default();
        slots[0] = stack::plain(item::BREAD, 37);
        for row in rules["chests"].as_array().unwrap() {
            let mut drops = fresh();
            let id = match row[0].as_str().unwrap() {
                "CHEST" => item::CHEST,
                "TRAPPED_CHEST" => item::TRAPPED_CHEST,
                _ => unreachable!(),
            };
            let enabled = row[1].as_bool().unwrap();
            let before = drops.scatter.item.state();
            let batch = drops.prepare_chest(POS, &slots, Some(id), enabled).unwrap();
            drops.commit_chest(batch);
            let counts: Vec<_> = drops.items.iter().map(|d| d.stack.count()).collect();
            assert_eq!(row[3], json!(counts));
            assert_eq!(row[4], drops.scatter.level.next_long().to_string());
            assert_eq!(enabled, drops.scatter.item.state() != before);
        }
    }
}

#[test]
fn allocation_reserves_the_block_reward_and_preserves_both_sources_on_rejection() {
    let slots = slots();
    let mut drops = Drops::default();
    let expected = drops
        .prepare_chest(POS, &slots, Some(item::CHEST), true)
        .unwrap();
    let limit = DROP_LIMIT - expected.items.len();
    for _ in 0..=limit {
        drops.add(super::super::native::item("dirt", 1));
    }
    let before = drops.scatter.clone();
    assert!(drops
        .prepare_chest(POS, &slots, Some(item::CHEST), true)
        .is_none());
    assert_eq!(drops.items.len(), limit + 1);
    assert_eq!(drops.scatter.item.state(), before.item.state());
    assert_eq!(drops.scatter.level.state(), before.level.state());
    assert!(drops.prepare_chest(POS, &slots, None, true).is_some());
    assert!(drops
        .prepare_chest(POS, &slots, Some(item::CHEST), false)
        .is_some());
    drops.items.pop();
    let accepted = drops
        .prepare_chest(POS, &slots, Some(item::CHEST), true)
        .unwrap();
    drops.commit_chest(accepted);
    assert_eq!(drops.scatter.level.state(), expected.next.level.state());
    assert_eq!(drops.scatter.item.state(), expected.next.item.state());
    assert_eq!(drops.items.len(), DROP_LIMIT);
    assert_eq!(drops.items.last().unwrap().stack.id(), "minecraft:chest");
    assert_eq!(
        drops.items[limit..]
            .iter()
            .map(|d| d.stack.count())
            .sum::<i32>(),
        113
    );
}
