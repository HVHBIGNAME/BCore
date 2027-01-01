#![forbid(unsafe_code)]
//! Vanilla registry identities shared by generation, protocol and persistence.
//!
//! Static registries are extracted from the authenticated server artifact. Dynamic
//! registry order is synchronized during configuration. State properties and names
//! identify blocks across versions; numeric IDs apply only to this contract.

mod generated;
pub use generated::*;
mod items;
pub use items::{gameplay_item_id, remap_26_3_item_to_gameplay, remap_gameplay_item_to_26_3};

#[path = "../data/generated_26_3.rs"]
#[allow(dead_code)]
mod generated_26_3;

/// Default 26.3 identity. Unsuffixed constants belong to the legacy registry.
pub const MC_VERSION_26_3: &str = generated_26_3::MC_VERSION;
pub const PROTOCOL_VERSION_26_3: i32 = generated_26_3::PROTOCOL_VERSION;
pub const DATA_VERSION_26_3: i32 = generated_26_3::DATA_VERSION;
pub const SERVER_JAR_SHA256_26_3: &str = generated_26_3::SERVER_JAR_SHA256;
pub const BLOCK_STATE_COUNT_26_3: usize = generated_26_3::BLOCK_STATE_COUNT;
pub const BIOME_COUNT_26_3: usize = generated_26_3::BIOME_COUNT;
pub const REGISTRY_FINGERPRINT_26_3: [u8; 32] = generated_26_3::REGISTRY_FINGERPRINT;

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Deserialize)]
pub struct RegistryEntry {
    pub id: u32,
    pub key: String,
}

#[derive(Debug, Deserialize)]
pub struct BlockState {
    pub id: u32,
    pub name: String,
    pub properties: BTreeMap<String, String>,
    pub default: bool,
}

#[derive(Debug, Deserialize)]
pub struct VanillaRegistries {
    pub minecraft: String,
    pub protocol: i32,
    pub data_version: i32,
    pub jar_sha256: String,
    pub registries: BTreeMap<String, Vec<RegistryEntry>>,
    pub states: Vec<BlockState>,
}

pub fn vanilla() -> &'static VanillaRegistries {
    static REGISTRIES: OnceLock<VanillaRegistries> = OnceLock::new();
    REGISTRIES.get_or_init(|| {
        let value: VanillaRegistries =
            serde_json::from_str(include_str!("../data/registries_26_2.json"))
                .expect("authenticated vanilla registry data");
        assert_eq!(value.minecraft, MC_VERSION);
        assert_eq!(value.protocol, PROTOCOL_VERSION);
        assert_eq!(value.data_version, DATA_VERSION);
        assert_eq!(value.jar_sha256, SERVER_JAR_SHA256);
        assert_eq!(value.states.len(), BLOCK_STATE_COUNT);
        for (id, state) in value.states.iter().enumerate() {
            assert_eq!(state.id as usize, id);
        }
        for entries in value.registries.values() {
            for (id, entry) in entries.iter().enumerate() {
                assert_eq!(entry.id as usize, id);
            }
        }
        assert_eq!(value.registries["BIOME"].len(), BIOME_COUNT);
        value
    })
}

pub fn block_state_name(id: u32) -> Option<&'static str> {
    vanilla()
        .states
        .get(id as usize)
        .map(|state| state.name.as_str())
}

pub fn registry_id(registry: &str, name: &str) -> Option<u32> {
    vanilla()
        .registries
        .get(registry)?
        .iter()
        .find(|entry| entry.key == name)
        .map(|entry| entry.id)
}

/// Resolve a registry key in the 26.2 table used by shared codecs.
pub fn registry_key(registry: &str, id: u32) -> Option<&'static str> {
    vanilla()
        .registries
        .get(registry)?
        .get(id as usize)
        .map(|entry| entry.key.as_str())
}

/// Authenticated registry data for the default protocol 777 wire format.
/// [`vanilla`] remains the separate 26.2 registry for legacy IDs.
pub fn vanilla_26_3() -> &'static VanillaRegistries {
    static REGISTRIES: OnceLock<VanillaRegistries> = OnceLock::new();
    REGISTRIES.get_or_init(|| {
        let value: VanillaRegistries =
            serde_json::from_str(include_str!("../data/registries_26_3.json"))
                .expect("authenticated 26.3 registry data");
        assert_eq!(value.minecraft, "26.3");
        assert_eq!(value.protocol, 777);
        assert_eq!(value.data_version, 5023);
        assert_eq!(value.jar_sha256, generated_26_3::SERVER_JAR_SHA256);
        assert_eq!(value.states.len(), 35723);
        for (id, state) in value.states.iter().enumerate() {
            assert_eq!(state.id as usize, id);
        }
        for (registry, entries) in &value.registries {
            for (id, entry) in entries.iter().enumerate() {
                assert_eq!(entry.id as usize, id, "registry {registry}");
            }
        }
        assert_eq!(value.registries["BIOME"].len(), generated_26_3::BIOME_COUNT);
        let bytes = include_bytes!("../data/registries_26_3.json");
        let fingerprint: [u8; 32] = Sha256::digest(&bytes[..bytes.len() - 1]).into();
        assert_eq!(fingerprint, generated_26_3::REGISTRY_FINGERPRINT);
        value
    })
}

/// Resolve a registry key using the staged 26.3 native registry.
pub fn registry_id_26_3(registry: &str, name: &str) -> Option<u32> {
    vanilla_26_3()
        .registries
        .get(registry)?
        .iter()
        .find(|entry| entry.key == name)
        .map(|entry| entry.id)
}

/// Translate a 26.2 biome ID into its authenticated 26.3 ID by registry key.
/// Every 26.2 biome exists in 26.3 (58 keep shifting IDs around the new
/// `minecraft:dappled_forest` entry).
pub fn remap_biome_26_2_to_26_3(id: u32) -> Option<u32> {
    static MAPPING: OnceLock<Vec<u32>> = OnceLock::new();
    MAPPING
        .get_or_init(|| {
            let new_by_key: BTreeMap<&str, u32> = vanilla_26_3().registries["BIOME"]
                .iter()
                .map(|entry| (entry.key.as_str(), entry.id))
                .collect();
            vanilla().registries["BIOME"]
                .iter()
                .map(|entry| {
                    *new_by_key
                        .get(entry.key.as_str())
                        .expect("every 26.2 biome exists in the 26.3 registry")
                })
                .collect()
        })
        .get(id as usize)
        .copied()
}

/// Translate a 26.3 biome ID back to its 26.2 internal ID.
/// `minecraft:dappled_forest` has no 26.2 identity.
pub fn remap_biome_26_3_to_26_2(id: u32) -> Option<u32> {
    static MAPPING: OnceLock<Vec<u32>> = OnceLock::new();
    MAPPING
        .get_or_init(|| {
            let mut inverse = vec![u32::MAX; BIOME_COUNT_26_3];
            for source in 0..BIOME_COUNT as u32 {
                let target = remap_biome_26_2_to_26_3(source).expect("mapped biome");
                inverse[target as usize] = source;
            }
            inverse
        })
        .get(id as usize)
        .copied()
        .filter(|source| *source != u32::MAX)
}

/// Worldgen-internal biome IDs extend the legacy 26.2 table with one synthetic
/// ID for `minecraft:dappled_forest` (the only 26.3 biome without a 26.2 ID).
pub const WORLDGEN_BIOME_DAPPLED_FOREST: u32 = BIOME_COUNT as u32;
pub const WORLDGEN_BIOME_COUNT: usize = BIOME_COUNT + 1;

/// Worldgen-internal block-state IDs keep all 32,366 legacy 26.2 IDs and append
/// the 3,357 new 26.3 states as a contiguous synthetic tail.
pub const WORLDGEN_STATE_EXTENSION_BASE: u32 = BLOCK_STATE_COUNT as u32;
pub const WORLDGEN_STATE_COUNT: usize = BLOCK_STATE_COUNT_26_3;

fn worldgen_state_extension_pairs() -> &'static [(u32, u32)] {
    static PAIRS: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    PAIRS.get_or_init(|| {
        #[derive(Deserialize)]
        struct Mapping {
            minecraft: String,
            protocol: i32,
            jar_sha256: String,
            base: u32,
            state_count: usize,
            pairs: Vec<[u32; 2]>,
        }
        let mapping: Mapping =
            serde_json::from_str(include_str!("../data/state-extension-26_3.json"))
                .expect("valid 26.3 worldgen state extension mapping");
        assert_eq!(mapping.minecraft, MC_VERSION_26_3);
        assert_eq!(mapping.protocol, PROTOCOL_VERSION_26_3);
        assert_eq!(mapping.jar_sha256, SERVER_JAR_SHA256_26_3);
        assert_eq!(mapping.base, WORLDGEN_STATE_EXTENSION_BASE);
        assert_eq!(mapping.state_count, WORLDGEN_STATE_COUNT);
        assert_eq!(
            mapping.pairs.len(),
            WORLDGEN_STATE_COUNT - BLOCK_STATE_COUNT
        );
        let mut pairs = Vec::with_capacity(mapping.pairs.len());
        for (index, pair) in mapping.pairs.iter().enumerate() {
            let internal = WORLDGEN_STATE_EXTENSION_BASE + index as u32;
            assert_eq!(pair[0], internal);
            assert!((pair[1] as usize) < BLOCK_STATE_COUNT_26_3);
            pairs.push((pair[0], pair[1]));
        }
        pairs
    })
}

/// Map any worldgen-internal state ID (legacy or synthetic 26.3 extension) to
/// its authenticated 26.3 block-state ID.
pub fn remap_worldgen_state_to_26_3(id: u32) -> Option<u32> {
    if (id as usize) < BLOCK_STATE_COUNT {
        return remap_block_state_26_2_to_26_3(id);
    }
    let index = (id.checked_sub(WORLDGEN_STATE_EXTENSION_BASE)?) as usize;
    worldgen_state_extension_pairs()
        .get(index)
        .map(|pair| pair.1)
}

/// Map any authenticated 26.3 block-state ID back to the worldgen-internal
/// extended state space.
pub fn remap_26_3_state_to_worldgen(id: u32) -> Option<u32> {
    if let Some(legacy) = remap_block_state_26_3_to_26_2(id) {
        return Some(legacy);
    }
    if (id as usize) >= BLOCK_STATE_COUNT_26_3 {
        return None;
    }
    static INVERSE: OnceLock<Vec<u32>> = OnceLock::new();
    INVERSE
        .get_or_init(|| {
            let mut inverse = vec![u32::MAX; BLOCK_STATE_COUNT_26_3];
            for &(internal, native) in worldgen_state_extension_pairs() {
                inverse[native as usize] = internal;
            }
            inverse
        })
        .get(id as usize)
        .copied()
        .filter(|internal| *internal != u32::MAX)
}

/// Translate an extended worldgen-internal biome ID to its 26.3 ID.
pub fn remap_worldgen_biome_to_26_3(id: u32) -> Option<u32> {
    if id == WORLDGEN_BIOME_DAPPLED_FOREST {
        return registry_id_26_3("BIOME", "minecraft:dappled_forest");
    }
    remap_biome_26_2_to_26_3(id)
}

/// Translate a 26.3 biome ID back to an extended worldgen-internal ID.
pub fn remap_biome_26_3_to_worldgen(id: u32) -> Option<u32> {
    if Some(id) == registry_id_26_3("BIOME", "minecraft:dappled_forest") {
        return Some(WORLDGEN_BIOME_DAPPLED_FOREST);
    }
    remap_biome_26_3_to_26_2(id)
}

/// Translate a 26.2 block-state ID into its authenticated 26.3 ID.
/// `None` means the source ID is outside the published 26.2 state table.
pub fn remap_block_state_26_2_to_26_3(id: u32) -> Option<u32> {
    static MAPPING: OnceLock<Vec<u32>> = OnceLock::new();
    MAPPING
        .get_or_init(|| {
            let raw: std::collections::BTreeMap<String, u32> =
                serde_json::from_str(include_str!("../data/state-mapping_26_2_to_26_3.json"))
                    .expect("authenticated 26.2 to 26.3 state mapping");
            let mut mapping = vec![u32::MAX; BLOCK_STATE_COUNT];
            for (source, target) in raw {
                let source: usize = source.parse().expect("numeric source state ID");
                assert!(source < mapping.len());
                assert!(target < generated_26_3::BLOCK_STATE_COUNT as u32);
                mapping[source] = target;
            }
            assert!(mapping.iter().all(|target| *target != u32::MAX));
            mapping
        })
        .get(id as usize)
        .copied()
        .filter(|target| *target != u32::MAX)
}

/// Translate a 26.3 block-state ID back to its 26.2 internal ID.
/// Returns `None` for states introduced only in 26.3.
pub fn remap_block_state_26_3_to_26_2(id: u32) -> Option<u32> {
    static MAPPING: OnceLock<Vec<u32>> = OnceLock::new();
    MAPPING
        .get_or_init(|| {
            let mut inverse = vec![u32::MAX; BLOCK_STATE_COUNT_26_3];
            for source in 0..BLOCK_STATE_COUNT as u32 {
                let target = remap_block_state_26_2_to_26_3(source).expect("mapped state");
                assert_eq!(
                    inverse[target as usize],
                    u32::MAX,
                    "26.2 to 26.3 state mapping must be injective"
                );
                inverse[target as usize] = source;
            }
            inverse
        })
        .get(id as usize)
        .copied()
        .filter(|source| *source != u32::MAX)
}

/// Map a contiguous 26.2 block-state range into a contiguous 26.3 range.
pub fn remap_state_range_26_2_to_26_3(start: u32, end: u32) -> Option<(u32, u32)> {
    if start >= end || end as usize > BLOCK_STATE_COUNT {
        return (start == end && (start as usize) <= BLOCK_STATE_COUNT).then_some((start, end));
    }
    let first = remap_block_state_26_2_to_26_3(start)?;
    for offset in 1..(end - start) {
        if remap_block_state_26_2_to_26_3(start + offset) != Some(first + offset) {
            return None;
        }
    }
    Some((first, first + (end - start)))
}

/// Translate any static registry entry ID from 26.2 to 26.3 by registry key.
pub fn remap_registry_id_26_2_to_26_3(registry: &str, id: u32) -> Option<u32> {
    let key = registry_key(registry, id)?;
    registry_id_26_3(registry, key)
}

/// Translate any static registry entry ID from 26.3 to its 26.2 internal ID.
pub fn remap_registry_id_26_3_to_26_2(registry: &str, id: u32) -> Option<u32> {
    let key = vanilla_26_3()
        .registries
        .get(registry)?
        .get(id as usize)?
        .key
        .as_str();
    vanilla()
        .registries
        .get(registry)?
        .iter()
        .find(|entry| entry.key == key)
        .map(|entry| entry.id)
}

/// Item IDs changed for 1465 of 1537 existing 26.2 items in 26.3.
pub fn remap_item_26_2_to_26_3(id: u32) -> Option<u32> {
    registry_key("ITEM", id)?;
    remap_gameplay_item_to_26_3(id)
}

pub fn remap_item_26_3_to_26_2(id: u32) -> Option<u32> {
    let old = remap_26_3_item_to_gameplay(id)?;
    registry_key("ITEM", old).map(|_| old)
}

/// Entity-type IDs changed for 125 of 158 existing 26.2 entity types in 26.3.
pub fn remap_entity_type_26_2_to_26_3(id: u32) -> Option<u32> {
    remap_registry_id_26_2_to_26_3("ENTITY_TYPE", id)
}

pub fn remap_entity_type_26_3_to_26_2(id: u32) -> Option<u32> {
    remap_registry_id_26_3_to_26_2("ENTITY_TYPE", id)
}

/// Map a contiguous 26.3 block-state range back into a contiguous 26.2 range.
pub fn remap_state_range_26_3_to_26_2(start: u32, end: u32) -> Option<(u32, u32)> {
    if start >= end || end as usize > BLOCK_STATE_COUNT_26_3 {
        return (start == end && (start as usize) <= BLOCK_STATE_COUNT_26_3)
            .then_some((start, end));
    }
    let first = remap_block_state_26_3_to_26_2(start)?;
    for offset in 1..(end - start) {
        if remap_block_state_26_3_to_26_2(start + offset) != Some(first + offset) {
            return None;
        }
    }
    Some((first, first + (end - start)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn registry_identity_matches_the_published_fingerprint() {
        let bytes = include_bytes!("../data/registries_26_2.json");
        assert_eq!(bytes.last(), Some(&b'\n'));
        let fingerprint: [u8; 32] = Sha256::digest(&bytes[..bytes.len() - 1]).into();
        assert_eq!(fingerprint, REGISTRY_FINGERPRINT);
        let data = vanilla();
        assert_eq!(
            data.states[block_state::COPPER_ORE as usize].name,
            "minecraft:copper_ore"
        );
        assert_eq!(
            data.states[block_state::DEEPSLATE as usize].properties["axis"],
            "y"
        );
        assert_eq!(
            registry_id("ENTITY_TYPE", "minecraft:zombie"),
            Some(entity_type::ZOMBIE)
        );
        assert_eq!(
            registry_id("ATTRIBUTE", "minecraft:movement_speed"),
            Some(attribute::MOVEMENT_SPEED)
        );
    }

    #[test]
    fn staged_26_3_registry_and_state_remap_are_complete() {
        let data = vanilla_26_3();
        assert_eq!(data.registries["BIOME"].len(), generated_26_3::BIOME_COUNT);
        assert_eq!(
            registry_id_26_3("BLOCK", "minecraft:heavy_core"),
            Some(1277)
        );
        assert_eq!(remap_block_state_26_2_to_26_3(0), Some(0));
        assert_eq!(remap_block_state_26_2_to_26_3(32365), Some(35722));
        assert_eq!(remap_block_state_26_2_to_26_3(32366), None);
        for source in 0..BLOCK_STATE_COUNT as u32 {
            let target = remap_block_state_26_2_to_26_3(source).expect("state mapped");
            assert_eq!(remap_block_state_26_3_to_26_2(target), Some(source));
        }
        let mapped: std::collections::BTreeSet<u32> = (0..BLOCK_STATE_COUNT as u32)
            .map(|source| remap_block_state_26_2_to_26_3(source).unwrap())
            .collect();
        assert_eq!(mapped.len(), BLOCK_STATE_COUNT);
        assert_eq!(remap_block_state_26_3_to_26_2(35722), Some(32365));
        assert!(remap_block_state_26_3_to_26_2(35723).is_none());
        let new_only = (0..BLOCK_STATE_COUNT_26_3 as u32)
            .find(|id| !mapped.contains(id))
            .expect("26.3 added states");
        assert_eq!(remap_block_state_26_3_to_26_2(new_only), None);
        let range = remap_state_range_26_2_to_26_3(0, 4).expect("contiguous range");
        assert_eq!(
            remap_state_range_26_3_to_26_2(range.0, range.1),
            Some((0, 4))
        );
        assert_eq!(registry_id_26_3("NO_SUCH_REGISTRY", "minecraft:air"), None);
        assert_eq!(registry_id_26_3("BLOCK", "minecraft:no_such_block"), None);
    }

    #[test]
    fn staged_26_3_biome_remap_preserves_every_key() {
        assert_eq!(MC_VERSION_26_3, "26.3");
        assert_eq!(PROTOCOL_VERSION_26_3, 777);
        assert_eq!(DATA_VERSION_26_3, 5023);
        assert_eq!(BLOCK_STATE_COUNT_26_3, 35723);
        assert_eq!(BIOME_COUNT_26_3, 67);
        assert_eq!(remap_biome_26_2_to_26_3(0), Some(0));
        assert_eq!(remap_biome_26_2_to_26_3(8), Some(9), "dark_forest shifted");
        assert_eq!(remap_biome_26_2_to_26_3(65), Some(66));
        assert_eq!(remap_biome_26_2_to_26_3(66), None);
        for source in 0..BIOME_COUNT as u32 {
            let target = remap_biome_26_2_to_26_3(source).expect("biome mapped");
            assert_eq!(
                vanilla_26_3().registries["BIOME"][target as usize].key,
                vanilla().registries["BIOME"][source as usize].key
            );
            assert_eq!(remap_biome_26_3_to_26_2(target), Some(source));
        }
        assert_eq!(remap_biome_26_3_to_26_2(8), None);
        assert_eq!(
            registry_id_26_3("BIOME", "minecraft:dappled_forest"),
            Some(8)
        );
        assert_eq!(
            vanilla_26_3().registries["BIOME"][9].key,
            "minecraft:dark_forest"
        );
        assert_eq!(registry_key("BIOME", 9), Some("minecraft:deep_cold_ocean"));
        assert_eq!(registry_key("BIOME", 999), None);
    }

    #[test]
    fn staged_26_3_item_and_entity_remaps_cover_all_legacy_keys() {
        for source in 0..vanilla().registries["ITEM"].len() as u32 {
            let target = remap_item_26_2_to_26_3(source).expect("item mapped");
            assert_eq!(remap_item_26_3_to_26_2(target), Some(source));
            assert_eq!(
                vanilla_26_3().registries["ITEM"][target as usize].key,
                vanilla().registries["ITEM"][source as usize].key
            );
        }
        for source in 0..vanilla().registries["ENTITY_TYPE"].len() as u32 {
            let target = remap_entity_type_26_2_to_26_3(source).expect("entity type mapped");
            assert_eq!(remap_entity_type_26_3_to_26_2(target), Some(source));
            assert_eq!(
                vanilla_26_3().registries["ENTITY_TYPE"][target as usize].key,
                vanilla().registries["ENTITY_TYPE"][source as usize].key
            );
        }
        assert_eq!(
            remap_item_26_2_to_26_3(registry_id("ITEM", "minecraft:diamond_block").unwrap()),
            registry_id_26_3("ITEM", "minecraft:diamond_block")
        );
        let mapped: std::collections::BTreeSet<u32> = (0..vanilla().registries["ITEM"].len()
            as u32)
            .map(|source| remap_item_26_2_to_26_3(source).unwrap())
            .collect();
        let new_only = (0..vanilla_26_3().registries["ITEM"].len() as u32)
            .find(|id| !mapped.contains(id))
            .expect("26.3 added items");
        assert_eq!(remap_item_26_3_to_26_2(new_only), None);
        assert_eq!(remap_item_26_2_to_26_3(9999), None);
    }

    #[test]
    fn worldgen_state_extension_maps_every_new_26_3_state() {
        assert_eq!(WORLDGEN_STATE_EXTENSION_BASE, 32366);
        assert_eq!(WORLDGEN_STATE_COUNT, 35723);
        assert_eq!(remap_block_state_26_2_to_26_3(32366), None);
        for internal in WORLDGEN_STATE_EXTENSION_BASE..WORLDGEN_STATE_COUNT as u32 {
            let native = remap_worldgen_state_to_26_3(internal).expect("new state mapped");
            assert!(remap_block_state_26_3_to_26_2(native).is_none());
            assert_eq!(remap_26_3_state_to_worldgen(native), Some(internal));
        }
        assert_eq!(
            remap_worldgen_state_to_26_3(WORLDGEN_STATE_COUNT as u32),
            None
        );
        assert_eq!(remap_26_3_state_to_worldgen(0), Some(0));
        assert_eq!(remap_worldgen_state_to_26_3(32365), Some(35722));
    }
}
