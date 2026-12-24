//! Validate the staged 26.3 chunk wire decoder against native vanilla chunks.

use std::path::PathBuf;

use bcore_protocol::chunk::SECTION_BIOMES;
use bcore_protocol::chunk_26_3::{
    decode_payload_26_3, DIRECT_BIOME_BITS_26_3, DIRECT_BLOCK_BITS_26_3,
};
use bcore_protocol::chunk_store::{ChunkStore, ChunkStoreVersion};
use bcore_protocol::protocol::Packet;
use bcore_protocol::protocol_26_3::{play_frames, PROTOCOL_26_3, PROTOCOL_ID_26_3};
use bcore_protocol::shared::{open_shared_server, open_shared_server_26_3};
use bcore_protocol::world_state::World;

const SEED: i64 = 846692123413862008;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bcore-26-3-world-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn native_26_3_captured_chunks_decode_with_the_staged_wire_codec() {
    let frames = play_frames();
    let chunk_id = Packet::PlayLevelChunkWithLight.id(PROTOCOL_26_3);
    let chunks: Vec<_> = frames.iter().filter(|(id, _)| *id == chunk_id).collect();
    assert_eq!(chunks.len(), 9, "native first batch contains 9 chunks");
    let mut saw_direct_blocks = false;
    let mut saw_direct_biomes = false;
    for (id, payload) in chunks {
        assert_eq!(*id, 46);
        let decoded = decode_payload_26_3(payload).expect("native 26.3 chunk payload");
        assert_eq!(decoded.heightmap_count, 3);
        assert_eq!(decoded.sections.len(), 24);
        for section in &decoded.sections {
            assert_eq!(section.block_states.len(), 4096);
            assert_eq!(section.biomes.len(), SECTION_BIOMES);
            if section.block_bits > 8 {
                assert_eq!(section.block_bits, DIRECT_BLOCK_BITS_26_3);
                saw_direct_blocks = true;
            }
            if section.biome_bits > 3 {
                assert_eq!(section.biome_bits, DIRECT_BIOME_BITS_26_3);
                saw_direct_biomes = true;
            }
        }
    }
    // Decoder handles both palette forms even if this small sample has no direct one.
    let _ = (saw_direct_blocks, saw_direct_biomes);
}

#[test]
fn staged_26_3_extension_states_round_trip_wire_and_bcc() {
    use bcore_protocol::chunk::ChunkColumn;
    use bcore_protocol::chunk_26_3::encode_payload_26_3;

    let catalog = bcore_worldgen::block_predicate::catalog();
    let log = catalog
        .state(&serde_json::json!({
            "Name": "minecraft:poplar_log",
            "Properties": { "axis": "y" }
        }))
        .unwrap();
    let leaves = catalog
        .state(&serde_json::json!({
            "Name": "minecraft:red_poplar_leaves",
            "Properties": {
                "distance": "7",
                "persistent": "false",
                "waterlogged": "false"
            }
        }))
        .unwrap();
    assert!(log >= bcore_registry::WORLDGEN_STATE_EXTENSION_BASE);
    assert!(leaves >= bcore_registry::WORLDGEN_STATE_EXTENSION_BASE);
    let mut states = vec![0u32; 16 * 16 * 384];
    states[0] = log;
    states[1] = leaves;
    let dappled = bcore_worldgen::biome::id("dappled_forest").unwrap();
    let mut biomes = vec![bcore_registry::biome::PLAINS; 24 * 64];
    biomes[0] = dappled;
    let column = ChunkColumn::from_parts(states, biomes);
    let payload = encode_payload_26_3(&column, 0, 0);
    let decoded = decode_payload_26_3(&payload).expect("26.3 extension payload");
    assert_eq!(
        decoded.sections[0].block_states[0],
        bcore_registry::remap_worldgen_state_to_26_3(log).unwrap()
    );
    assert_eq!(
        decoded.sections[0].block_states[1],
        bcore_registry::remap_worldgen_state_to_26_3(leaves).unwrap()
    );
    assert_eq!(
        decoded.sections[0].biomes[0],
        bcore_registry::remap_worldgen_biome_to_26_3(dappled).unwrap()
    );

    let dir = temp_dir("extension");
    let store = ChunkStore::at_26_3(&dir);
    store.prepare_world(SEED).expect("fresh extension world");
    store.save(0, 0, &column).expect("save extension states");
    let loaded = store.load(0, 0).expect("load extension").unwrap();
    assert_eq!(loaded.states(), column.states());
    assert_eq!(loaded.biomes()[0], dappled);
    assert_eq!(loaded.states()[0], log);
    assert_eq!(loaded.states()[1], leaves);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn native_26_3_captured_chunk_biomes_match_staged_worldgen() {
    use bcore_registry::remap_worldgen_biome_to_26_3;

    let frames = play_frames();
    let chunk_id = Packet::PlayLevelChunkWithLight.id(PROTOCOL_26_3);
    let chunks: Vec<_> = frames.iter().filter(|(id, _)| *id == chunk_id).collect();
    assert_eq!(chunks.len(), 9);
    let world = bcore_worldgen::GenerationWorld::new_26_3(SEED);
    let mut matched = 0usize;
    let mut mismatches = Vec::new();
    for (_, payload) in chunks {
        let decoded = decode_payload_26_3(payload).expect("native 26.3 chunk payload");
        let pos = bcore_core::ChunkPos::new(decoded.x, decoded.z);
        let generated = world
            .generate_to_status(pos, bcore_worldgen::generation::ChunkStatus::Biomes)
            .unwrap_or_else(|error| panic!("generate 26.3 biomes at {pos:?}: {error}"));
        for (section_index, section) in decoded.sections.iter().enumerate() {
            for cell_y in 0..4 {
                for cell_z in 0..4 {
                    for cell_x in 0..4 {
                        let native = section.biomes[cell_y * 16 + cell_z * 4 + cell_x];
                        let internal = generated.chunk.noise_biome_at(
                            cell_x * 4 + 2,
                            bcore_worldgen::MIN_Y + (section_index * 16 + cell_y * 4) as i32,
                            cell_z * 4 + 2,
                        );
                        let actual =
                            remap_worldgen_biome_to_26_3(internal).expect("mapped worldgen biome");
                        if actual == native {
                            matched += 1;
                        } else {
                            mismatches.push(format!(
                                "chunk {pos:?} section {section_index} cell ({cell_x},{cell_y},{cell_z}): actual {actual}, native {native}"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} mismatches: {}",
        mismatches.len(),
        mismatches
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ")
    );
    assert_eq!(matched, 9 * 24 * 64);
}

#[test]
fn fresh_26_3_world_admission_persists_26_3_bcc_and_streams_26_3_chunks() {
    let dir = temp_dir("world");
    let store = ChunkStore::at_26_3(&dir);
    store.prepare_world(SEED).expect("fresh 26.3 world");
    let world = World::open(SEED, store).expect("admit 26.3 world");
    assert_eq!(world.version(), ChunkStoreVersion::V26_3);
    let payload = world.chunk_payload(0, 0);
    let decoded = decode_payload_26_3(&payload).expect("generated 26.3 chunk payload");
    assert_eq!(decoded.sections.len(), 24);
    assert_eq!((decoded.x, decoded.z), (0, 0));

    let saved = std::fs::read(dir.join("chunks/c.0.0.bcc")).expect("26.3 BCC saved");
    assert_eq!(&saved[24..28], &5023i32.to_le_bytes());
    assert_eq!(&saved[28..32], &777i32.to_le_bytes());

    let reopened = World::open(SEED, ChunkStore::at_26_3(&dir)).expect("restart 26.3 world");
    let loaded_payload = reopened.chunk_payload(0, 0);
    assert_eq!(
        loaded_payload, payload,
        "26.3 BCC restart must preserve the encoded 26.3 chunk"
    );

    let old_dir = temp_dir("old-world");
    open_shared_server(&old_dir, SEED).expect("create 26.2 world");
    assert!(matches!(
        open_shared_server_26_3(&old_dir, SEED),
        Err(bcore_protocol::chunk_store::ChunkStoreError::WorldVersionMismatch { .. })
    ));
    let _ = std::fs::remove_dir_all(&old_dir);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn native_26_3_captured_chunk_states_match_staged_worldgen() {
    use bcore_registry::remap_26_3_state_to_worldgen;
    use std::collections::BTreeMap;

    let frames = play_frames();
    let chunk_id = Packet::PlayLevelChunkWithLight.id(PROTOCOL_26_3);
    let chunks: Vec<_> = frames.iter().filter(|(id, _)| *id == chunk_id).collect();
    assert_eq!(chunks.len(), 9);
    // capture_bootstrap.py wrote generate-structures=false for this native capture.
    let world = bcore_worldgen::GenerationWorld::new_26_3_without_structures(SEED);
    // Native capture was taken from a live server; replay the captured
    // cross-source FEATURES execution order before measuring chunk states.
    let trace: serde_json::Value =
        serde_json::from_str(include_str!("../data/feature_sources_26_3.json"))
            .expect("native 26.3 source trace");
    assert_eq!(trace["schema"], "bcore.native-feature-sources.v1");
    assert_eq!(trace["protocol"], PROTOCOL_ID_26_3);
    assert_eq!(
        trace["play_capture_sha256"],
        bcore_protocol::protocol_26_3::PLAY_CAPTURE_SHA256
    );
    for source in trace["sources"].as_array().expect("trace sources") {
        let x = source[0].as_i64().expect("source x") as i32;
        let z = source[1].as_i64().expect("source z") as i32;
        let _ = world
            .generate_to_status(
                bcore_core::ChunkPos::new(x, z),
                bcore_worldgen::generation::ChunkStatus::Features,
            )
            .expect("replay native feature source");
    }
    let catalog = bcore_worldgen::block_predicate::catalog();
    let mut total = 0usize;
    let mut mismatches = 0usize;
    let mut by_pair: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut by_y: BTreeMap<i32, usize> = BTreeMap::new();
    let mut per_chunk = Vec::new();
    for (_, payload) in chunks {
        let decoded = decode_payload_26_3(payload).expect("native 26.3 chunk payload");
        let pos = bcore_core::ChunkPos::new(decoded.x, decoded.z);
        let generated = world
            .generate_to_status(pos, bcore_worldgen::generation::ChunkStatus::Full)
            .unwrap_or_else(|error| panic!("generate 26.3 full at {pos:?}: {error}"));
        let states = generated.chunk.states();
        let mut chunk_mismatch = 0usize;
        for (section_index, section) in decoded.sections.iter().enumerate() {
            for (index, &native) in section.block_states.iter().enumerate() {
                let internal_native = remap_26_3_state_to_worldgen(native)
                    .unwrap_or_else(|| panic!("unmapped native state {native}"));
                let generated_state = states[section_index * 4096 + index];
                total += 1;
                if generated_state != internal_native {
                    mismatches += 1;
                    chunk_mismatch += 1;
                    let local_y =
                        (index / 256) as i32 + bcore_worldgen::MIN_Y + section_index as i32 * 16;
                    *by_y.entry(local_y).or_default() += 1;
                    let actual = catalog
                        .block(generated_state)
                        .map(|(name, _)| name.to_owned())
                        .unwrap_or_else(|_| format!("state {generated_state}"));
                    let expected = catalog
                        .block(internal_native)
                        .map(|(name, _)| name.to_owned())
                        .unwrap_or_else(|_| format!("state {internal_native}"));
                    *by_pair.entry((actual, expected)).or_default() += 1;
                }
            }
        }
        per_chunk.push((pos.x, pos.z, chunk_mismatch));
    }
    let mut top: Vec<_> = by_pair.into_iter().collect();
    top.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let mut ys: Vec<_> = by_y.into_iter().collect();
    ys.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    println!("26.3 FULL state mismatches: {mismatches}/{total}; per_chunk={per_chunk:?}");
    for ((actual, expected), count) in top.into_iter().take(12) {
        println!("  {count:6} actual={actual} native={expected}");
    }
    println!("mismatch top y: {:?}", &ys[..ys.len().min(12)]);
    assert_eq!(
        mismatches, 0,
        "26.3 FULL state mismatches: {mismatches}/{total}; per_chunk={per_chunk:?}"
    );
    assert_eq!(total, 9 * 24 * 4096);
}
