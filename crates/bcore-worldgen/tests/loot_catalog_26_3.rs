use bcore_worldgen::loot::{CatalogSources, LootEngine};
use bcore_worldgen::WorldgenVersion;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn stacks_from_another_catalog_cannot_receive_patches_or_be_installed_in_a_chest() {
    use bcore_worldgen::block_entity::{ChestInventory, ChestSlots};
    let owner = LootEngine::vanilla_for(WorldgenVersion::V26_3).unwrap();
    let reloaded = LootEngine::from_sources(CatalogSources::VANILLA_26_3).unwrap();
    for source in [&reloaded, LootEngine::vanilla().unwrap()] {
        let mut item = source.item_stack("iron_sword", 1).unwrap();
        let original = item.clone();
        assert!(owner.set_component(&mut item, "damage", json!(4)).is_err());
        assert_eq!(item, original);
        let mut slots = ChestSlots::default();
        slots[26] = Some(item);
        assert!(ChestInventory::with_slots(owner, slots, None, 0).is_err());
    }
}

#[test]
fn both_jvm_catalogs_use_their_own_native_ids_defaults_limits_and_ordered_tags() {
    let engine = LootEngine::vanilla_for(WorldgenVersion::V26_3).unwrap();
    let old = LootEngine::vanilla().unwrap();
    let sources = CatalogSources::VANILLA_26_3;
    let wire: Value = serde_json::from_str(include_str!("data/item_catalog_26_3.json")).unwrap();
    for (name, data) in [
        ("items.json", sources.items),
        ("registry-types.json", sources.registry_types),
        ("enchantment.json", sources.enchantments),
        ("chests.json", sources.tables),
    ] {
        assert_eq!(
            wire["files_sha256"][name],
            format!("{:x}", Sha256::digest(data))
        );
    }
    let data: Value = serde_json::from_str(sources.items).unwrap();
    let registry = bcore_registry::vanilla_26_3();
    let entities: BTreeSet<_> = data["block_entity_items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert_eq!(entities.len(), 139);
    let rows = data["items_native_order"].as_array().unwrap();
    assert_eq!(rows.len(), registry.registries["ITEM"].len());
    let mut limits = BTreeMap::new();
    for (entry, row) in registry.registries["ITEM"].iter().zip(rows) {
        let stack = engine.item_stack(&entry.key, 1).unwrap();
        assert!(engine.owns(&stack) && !old.owns(&stack));
        assert_eq!(stack, engine.item_stack_by_id(entry.id, 1).unwrap());
        assert_eq!(stack.numeric_id(), entry.id);
        assert_eq!(
            Some(stack.gameplay_id()),
            bcore_registry::gameplay_item_id(&entry.key)
        );
        assert_eq!(
            stack.definition().places_block_entity(),
            Some(entities.contains(entry.key.as_str()))
        );
        assert_eq!(
            json!(stack.definition().defaults()),
            row["components"]["persistent"]
        );
        assert_eq!(row["max_stack_size"], stack.max_stack_size());
        assert_eq!(stack.is_empty(), entry.id == 0);
        if stack.is_empty() {
            continue;
        }
        if let Ok(previous) = old.item_stack(&entry.key, 1) {
            assert_eq!(previous.numeric_id(), stack.gameplay_id());
            assert_eq!(previous.max_stack_size(), stack.max_stack_size());
            assert_eq!(
                previous.component("minecraft:swing_animation"),
                stack.component("minecraft:attack_animation")
            );
            assert!(!previous.same_item_and_components(&stack));
        } else {
            assert!(old.item_stack_from_json(&stack.to_json()).is_err());
            *limits.entry(stack.max_stack_size()).or_insert(0) += 1;
        }
        let full = stack.with_count(stack.max_stack_size());
        assert_eq!(
            engine
                .item_stack_from_json(&full.to_nbt().unwrap().to_json())
                .unwrap()
                .unwrap(),
            full
        );
    }
    assert_eq!(limits, BTreeMap::from([(1, 2), (16, 19), (64, 100)]));
    assert!(engine.item_stack_by_id(1658, 1).is_err());
    assert!(old.item_stack_by_id(1537, 1).is_err());
    for entry in &registry.registries["DATA_COMPONENT_TYPE"] {
        assert_eq!(engine.component_numeric_id(&entry.key), Some(entry.id));
    }
    let tags = data["tags"].as_array().unwrap();
    assert_eq!(tags.len(), 236);
    for row in tags {
        let actual: Vec<_> = engine
            .item_tag(row["tag"].as_str().unwrap())
            .unwrap()
            .map(|d| d.id())
            .collect();
        assert_eq!(json!(actual), row["members_native_order"]);
    }
    assert!(engine.item_tag("minecraft:brewing_fuel").is_none());
    assert!(old.item_tag("minecraft:brewing_fuel").is_some());
}
