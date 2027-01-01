//! The paired Java captures include the same fill with and without THIS_ENTITY.
//! Compare the full persistent stacks in slot order, including empty slots.
use bcore_worldgen::block_entity::ChestInventory;
use bcore_worldgen::loot::{self, ItemStack, LootContext, LootEngine, LootWorld};
use bcore_worldgen::structure::template::Nbt;
use bcore_worldgen::WorldgenVersion;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const FIXTURE: &str = include_str!("data/chest_loot_26_3.json");
const MINESHAFT: &str = "minecraft:chests/abandoned_mineshaft";

struct Location(Option<u32>);

impl LootWorld for Location {
    fn biome_if_loaded(&self, pos: [i32; 3]) -> loot::Result<Option<u32>> {
        assert_eq!(pos, [9, -47, 10]);
        assert!(self.0.is_some(), "unexpected biome lookup");
        Ok(self.0)
    }
}

#[test]
fn both_loaded_catalogs_agree_on_the_complete_supported_chest_table_set() {
    assert_eq!(
        format!("{:x}", Sha256::digest(FIXTURE)),
        "85de99f756af0248dba79abc2ca3e67c3e3ccaa7f4c4b80f3d21ad67e2c80fca"
    );
    let data: Value = serde_json::from_str(FIXTURE).unwrap();
    assert_eq!(data["repeat_matches"], true);
    assert_eq!(data["with_and_without_player_match"], true);
    assert_eq!(data["luck"].as_f64().unwrap().to_bits(), 0);
    let observed: BTreeSet<_> = data["fills"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .chain([MINESHAFT])
        .collect();
    assert_eq!(observed.len(), 53);
    for (version, release, digest) in [
        (
            "26.2",
            WorldgenVersion::V26_2,
            bcore_registry::SERVER_JAR_SHA256,
        ),
        (
            "26.3",
            WorldgenVersion::V26_3,
            bcore_registry::SERVER_JAR_SHA256_26_3,
        ),
    ] {
        let engine = LootEngine::vanilla_for(release).unwrap();
        let keys: BTreeSet<_> = engine
            .table_keys()
            .filter(|key| key.starts_with("minecraft:chests/") && engine.table(key).is_ok())
            .collect();
        assert_eq!(keys, observed);
        let row = &data[version];
        assert_eq!(row["jar_sha256"], digest);
        let excluded = row["excluded"].as_array().unwrap();
        assert_eq!(row["counts"]["tables"], keys.len() + excluded.len());
        for key in excluded {
            assert!(
                engine.table(key.as_str().unwrap()).is_err(),
                "{version} {key}"
            );
        }
    }
}

#[test]
fn every_seeded_fill_matches_both_servers_and_survives_typed_nbt() {
    for version in [WorldgenVersion::V26_2, WorldgenVersion::V26_3] {
        check_fills(LootEngine::vanilla_for(version).unwrap());
    }
}

fn check_fills(engine: &LootEngine) {
    let data: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut cases = 0;
    let mut occupied = 0;
    let mut components = BTreeSet::new();
    let common = data["fills"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, rows)| (key.as_str(), None, rows));
    let contextual = data["mineshaft"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(biome, rows)| {
            (
                MINESHAFT,
                Some(bcore_registry::registry_id("BIOME", biome).unwrap()),
                rows,
            )
        });
    for (key, biome, rows) in common.chain(contextual) {
        let location = Location(biome);
        for (seed, expected) in rows.as_object().unwrap() {
            let seed = seed.parse::<i64>().unwrap();
            let origin = match seed {
                826240632038851698 => [34.5, -49.5, -17.5],
                -5176942597052474429 => [9.5, -46.5, 18.5],
                _ => [9.5, -46.5, 10.5],
            };
            let mut chest =
                ChestInventory::with_slots(engine, std::array::from_fn(|_| None), Some(key), seed)
                    .unwrap();
            let context = LootContext::CHEST.with_location(Some(origin), &location);
            chest.unpack_with_context(engine, context).unwrap().unwrap();
            assert_eq!(chest.unpack(engine).unwrap(), None);
            assert_eq!(chest.loot_seed(), seed);
            let mut actual = json!({});
            for (index, stack) in chest.slots().iter().enumerate() {
                if let Some(stack) = stack {
                    assert!((1..=stack.max_stack_size()).contains(&stack.count()));
                    actual[index.to_string()] = ItemStack::to_json(stack);
                    components.extend(stack.persistent_patch().keys().cloned());
                    occupied += 1;
                }
            }
            assert_eq!(&actual, expected, "{key} seed {seed} biome {biome:?}");
            let mut nbt = Nbt::empty_compound();
            chest.write_nbt(&mut nbt).unwrap();
            let reopened = ChestInventory::from_nbt(engine, &nbt).unwrap();
            assert_eq!(reopened.slots(), chest.slots());
            assert_eq!(reopened.loot_table(), None);
            cases += 1;
        }
    }
    assert_eq!((cases, occupied, components.len()), (166, 1464, 7));
}
