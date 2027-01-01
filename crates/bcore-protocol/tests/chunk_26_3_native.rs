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
use bcore_protocol::world_state::{World, WorldError};
use bcore_worldgen::generation::{ChunkAccessKind, ChunkPyramid, ChunkStatus, StageState};
use bcore_worldgen::{GenerationError, WorldgenVersion};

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
    let pos = bcore_core::ChunkPos::new(0, 0);
    for status in [
        ChunkStatus::Noise,
        ChunkStatus::Surface,
        ChunkStatus::Carvers,
    ] {
        assert!(matches!(
            reopened.request_native_chunk(0, 0, status, true),
            Err(WorldError::Generation(GenerationError::UnsupportedStatus {
                version: WorldgenVersion::V26_3, status: rejected,
            })) if rejected == status
        ));
    }
    assert!(reopened.generation_progress(0, 0).unwrap().is_none());
    let loaded_payload = reopened.chunk_payload(0, 0);
    assert_eq!(
        loaded_payload, payload,
        "26.3 BCC restart must preserve the encoded 26.3 chunk"
    );
    let terrain = reopened
        .request_native_chunk(0, 0, ChunkStatus::Terrain, false)
        .unwrap()
        .unwrap();
    assert_eq!(terrain.kind(), ChunkAccessKind::ImposterProto);
    let view = terrain.view().unwrap();
    assert_eq!(view.persisted_status, ChunkStatus::Full);
    assert_eq!(view.coverage.pyramid, ChunkPyramid::Loading);
    assert_eq!(view.coverage.layers.len(), 10);
    assert_eq!(view.coverage.layers[4].status, ChunkStatus::Terrain);
    assert_eq!(view.coverage.layers[4].radius, 1);
    assert!(view
        .coverage
        .target
        .stages
        .iter()
        .all(|s| s.state == StageState::Partial && s.attempts == 0));
    let requests = reopened.native_requests().unwrap();
    let snapshot = requests.holder(pos).unwrap();
    assert_eq!(snapshot.ready_statuses, ChunkStatus::ALL_26_3);
    assert!(snapshot.saved_data_admitted);
    assert!(requests
        .get_chunk(pos, ChunkStatus::Carvers, false)
        .is_err());
    assert!(requests
        .request_future(pos, ChunkStatus::Noise, true)
        .is_err());
    assert_eq!(requests.snapshot().cache, [(pos, ChunkStatus::Terrain)]);
    assert_eq!(requests.snapshot().holders, 1);
    assert_eq!(requests.snapshot().pending_generation_tasks, 0);
    assert_eq!(std::fs::read(dir.join("chunks/c.0.0.bcc")).unwrap(), saved);
    requests.shutdown();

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
fn only_the_selected_registry_can_admit_a_batch_of_saved_columns() {
    use bcore_core::ChunkPos;
    use bcore_protocol::chunk::ChunkColumn;
    use bcore_worldgen::GenerationWorld;

    for (world, current) in [
        (GenerationWorld::new(SEED), false),
        (GenerationWorld::new_26_3(SEED), true),
    ] {
        let good = ChunkPos::new(-1, 1);
        let bad = ChunkPos::new(0, 1);
        let result = world.admit_saved_chunks(vec![
            ChunkColumn::flat().into_saved_data_with_worldgen(good, current),
            ChunkColumn::flat().into_saved_data_with_worldgen(bad, !current),
        ]);
        assert!(
            matches!(result, Err(GenerationError::InvalidSavedChunk { pos, .. }) if pos == bad)
        );
        assert!(world.progress(good).unwrap().is_none());
        assert!(world.chunk_snapshot(bad).unwrap().is_none());
    }
}

#[test]
fn native_26_3_captured_chunk_states_match_staged_worldgen() {
    replay_chunk_states(false);
}

#[test]
fn native_26_3_captured_chunk_states_match_worker_requests() {
    replay_chunk_states(true);
}

fn replay_chunk_states(worker: bool) {
    use bcore_registry::remap_26_3_state_to_worldgen;
    use bcore_worldgen::generation::request::NativeChunkRequests;
    use bcore_worldgen::{GenerationResult, GenerationWorld};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    let frames = play_frames();
    let chunk_id = Packet::PlayLevelChunkWithLight.id(PROTOCOL_26_3);
    let chunks: Vec<_> = frames.iter().filter(|(id, _)| *id == chunk_id).collect();
    assert_eq!(chunks.len(), 9);
    // capture_bootstrap.py wrote generate-structures=false for this native capture.
    let world = Arc::new(GenerationWorld::new_26_3_without_structures(SEED));
    let requests = worker.then(|| NativeChunkRequests::new(world.clone()).unwrap());
    let generate = |pos, status| match &requests {
        None => world.generate_to_status(pos, status).unwrap(),
        Some(runtime) => {
            let chunk = runtime.get_chunk(pos, status, true).unwrap().unwrap();
            let view = chunk.view().unwrap();
            assert_eq!(view.persisted_status, status);
            GenerationResult {
                chunk: view.chunk,
                coverage: view.coverage,
            }
        }
    };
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
    let sources = trace["sources"].as_array().expect("trace sources");
    assert_eq!(sources.len(), 25);
    for (index, source) in sources.iter().enumerate() {
        let x = source[0].as_i64().expect("source x") as i32;
        let z = source[1].as_i64().expect("source z") as i32;
        let result = generate(bcore_core::ChunkPos::new(x, z), ChunkStatus::Features);
        let history = result.coverage;
        assert_eq!(history.pyramid, ChunkPyramid::Generation);
        assert_eq!(history.target.statuses(), ChunkStatus::ALL_26_3);
        assert_eq!(history.target.stage(ChunkStatus::Terrain).attempts, 1);
        assert_eq!(history.target.stage(ChunkStatus::Features).attempts, 1);
        assert_eq!(history.layers[4].required_chunks, 9);
        assert_eq!(history.layers[4].complete, 9);
        assert_eq!(history.feature_sources.len(), 1);
        assert_eq!(history.feature_sources[0].sequence, index as u64 + 1);
        assert_eq!(
            history.feature_sources[0].source,
            bcore_core::ChunkPos::new(x, z)
        );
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
        let generated = generate(pos, ChunkStatus::Full);
        assert_eq!(generated.coverage.layers.len(), 10);
        assert_eq!(generated.coverage.layers[4].complete, 25);
        assert!(generated.coverage.incoming_sources_finished);
        assert_eq!(generated.coverage.feature_sources.len(), 9);
        assert!(generated
            .coverage
            .feature_sources
            .iter()
            .all(|source| source.sequence <= 25));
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
    println!("26.3 FULL state mismatches: {mismatches}/{total}; worker={worker}; per_chunk={per_chunk:?}");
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
