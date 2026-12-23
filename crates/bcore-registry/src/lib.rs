#![forbid(unsafe_code)]
//! Vanilla registry identities shared by generation, protocol and persistence.
//!
//! Static registries are extracted from the authenticated server artifact. Dynamic
//! registry order is synchronized during configuration. State properties and names
//! identify blocks across versions; numeric IDs apply only to this contract.

mod generated;
pub use generated::*;

#[path = "../data/generated_26_3.rs"]
#[allow(dead_code)]
mod generated_26_3;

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

/// Authenticated 26.3 registry data. This is deliberately separate from
/// [`vanilla`]: the active wire/runtime contract remains 26.2 until all packet
/// codecs have been migrated and validated against protocol 777 captures.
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
            assert!(remap_block_state_26_2_to_26_3(source).is_some());
        }
        assert_eq!(registry_id_26_3("NO_SUCH_REGISTRY", "minecraft:air"), None);
        assert_eq!(registry_id_26_3("BLOCK", "minecraft:no_such_block"), None);
    }
}
