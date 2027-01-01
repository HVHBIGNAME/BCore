use super::*;
use crate::generation::request::FullChunkStatus;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../data/feature_dependencies_26_1.json")).unwrap()
}

#[test]
fn both_pyramids_match_every_native_status_dependency_and_task_layer() {
    let native = fixture();
    assert_eq!(native["minecraft"], "26.1");
    assert_eq!(native["statuses"].as_array().unwrap().len(), 12);
    assert_eq!(check_graph(&native, WorldgenVersion::V26_2), 156);
}

fn check_graph(native: &Value, version: WorldgenVersion) -> usize {
    let stages = version.statuses();
    assert_eq!(native["statuses"].as_array().unwrap().len(), stages.len());
    assert_eq!(native["max_structure_distance"], 8);
    let mut layer_queries = 0;
    for (index, &status) in stages.iter().enumerate() {
        let row = &native["statuses"][index];
        assert_eq!(row["name"], status.name());
        assert_eq!(row["index"], index);
        assert_eq!(status.index_in(version), Some(index));
        assert_eq!(row["parent"], status.parent_in(version).unwrap().name());
        assert_eq!(row["chunk_type"], status.chunk_type());
        assert_eq!(row["heightmaps_after"], json!(status.heightmaps_after()));
        for (name, pyramid) in [
            ("generation", ChunkPyramid::Generation),
            ("loading", ChunkPyramid::Loading),
        ] {
            let row = &native["pyramids"][name]["steps"][index];
            let step = pyramid.step_for(version, status).unwrap();
            assert_eq!(step.index, index);
            assert_eq!(step.version(), version);
            assert_eq!(row["target_status"], step.target.name());
            assert_eq!(
                row["block_state_write_radius"],
                step.block_state_write_radius
            );
            for (field, deps) in [
                ("direct_dependencies", &step.direct),
                ("accumulated_dependencies", &step.accumulated),
            ] {
                assert_eq!(row[field]["radius"], deps.radius());
                assert_eq!(
                    row[field]["by_radius"],
                    json!(deps.by_radius.iter().map(|s| s.name()).collect::<Vec<_>>()),
                    "{name} {status} {field}"
                );
            }
            assert_eq!(
                step.layers().map(|(s, _)| s).collect::<Vec<_>>(),
                &stages[..=index]
            );
            for &layer in stages {
                match row["task_layer_radii"].get(layer.name()) {
                    Some(radius) => {
                        assert_eq!(
                            step.layer_radius(layer),
                            Some(radius.as_u64().unwrap() as usize),
                            "{name} {status} {layer}"
                        );
                        layer_queries += 1;
                    }
                    None => assert_eq!(step.layer_radius(layer), None),
                }
            }
        }
    }
    assert_eq!(
        native["decoration_steps"].as_array().unwrap().len(),
        DECORATION_STEPS.len()
    );
    for (index, name) in DECORATION_STEPS.iter().enumerate() {
        assert_eq!(
            native["decoration_steps"][index],
            json!({"index":index,"name":name})
        );
    }
    layer_queries
}

#[test]
fn feature_read_table_is_not_the_accumulated_planning_envelope() {
    check_queries(&fixture(), WorldgenVersion::V26_2);
}

fn check_queries(native: &Value, version: WorldgenVersion) {
    let mut neighbours = 0;
    for (name, pyramid) in [
        ("generation", ChunkPyramid::Generation),
        ("loading", ChunkPyramid::Loading),
    ] {
        let row = &native["feature_dependency_queries"][name];
        let pos =
            |v: &Value| ChunkPos::new(v[0].as_i64().unwrap() as i32, v[1].as_i64().unwrap() as i32);
        let center = pos(&row["center"]);
        let step = pyramid.step_for(version, ChunkStatus::Features).unwrap();
        for sample in row["neighbour_samples"].as_array().unwrap() {
            let target = pos(&sample["chunk"]);
            assert_eq!(
                sample["native_chessboard_distance"],
                chessboard_distance(center, target)
            );
            for (field, deps) in [
                ("direct_dependency", &step.direct),
                ("accumulated_dependency", &step.accumulated),
            ] {
                assert_eq!(
                    sample[field],
                    deps.at(center, target)
                        .map_or("outside_dependency_table", ChunkStatus::name)
                );
            }
            neighbours += 1;
        }
        for (field, deps) in [
            ("direct_get_radius_of_features", &step.direct),
            ("accumulated_get_radius_of_features", &step.accumulated),
        ] {
            assert_eq!(row[field]["throws"], "java.lang.IllegalArgumentException");
            assert_eq!(deps.radius_of(ChunkStatus::Features), None);
        }
        assert_eq!(step.layer_radius(ChunkStatus::Features), Some(0));
    }
    assert_eq!(neighbours, 14);
}

fn releases() -> Value {
    let bytes = include_bytes!("../../tests/data/chunk_graph_26_3.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "99fe683d68085becfb753136dd6d31e17a6e6954e71e38c271ab45be80ed57f3"
    );
    let data: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(data["schema"], "bcore.chunk-graph.v1");
    assert_eq!(data["repeat_matches"], true);
    assert_eq!(
        data["26.2"]["jar_sha256"],
        bcore_registry::SERVER_JAR_SHA256
    );
    assert_eq!(
        data["26.3"]["jar_sha256"],
        bcore_registry::SERVER_JAR_SHA256_26_3
    );
    assert_eq!(data["26.2"]["protocol"], bcore_registry::PROTOCOL_VERSION);
    assert_eq!(
        data["26.3"]["protocol"],
        bcore_registry::PROTOCOL_VERSION_26_3
    );
    data
}

#[test]
fn release_graphs_match_all_steps_and_exclude_foreign_stages() {
    let data = releases();
    use ChunkStatus::*;
    for (version, name, count, excluded) in [
        (WorldgenVersion::V26_2, "26.2", 156, &[Terrain][..]),
        (
            WorldgenVersion::V26_3,
            "26.3",
            110,
            &[Noise, Surface, Carvers][..],
        ),
    ] {
        assert_eq!(check_graph(&data[name], version), count);
        check_queries(&data[name], version);
        for &status in excluded {
            assert_eq!(status.index_in(version), None);
            assert_eq!(status.parent_in(version), None);
            assert_eq!(version.ticket_level(status), None);
            for pyramid in [ChunkPyramid::Generation, ChunkPyramid::Loading] {
                assert!(pyramid.step_for(version, status).is_none());
                for &target in version.statuses() {
                    let step = pyramid.step_for(version, target).unwrap();
                    assert_eq!(step.direct.radius_of(status), None);
                    assert_eq!(step.layer_radius(status), None);
                }
            }
        }
    }
}

#[test]
fn both_chunk_level_tables_match_every_u8_level_and_inverse_lookup() {
    let data = releases();
    use FullChunkStatus::*;
    for (version, name) in [
        (WorldgenVersion::V26_2, "26.2"),
        (WorldgenVersion::V26_3, "26.3"),
    ] {
        let tickets = &data[name]["tickets"];
        assert_eq!(tickets["max_level"], version.maximum_loading_level());
        assert_eq!(
            tickets["radius_around_full"],
            version.maximum_loading_level() - Full.ticket_level(version)
        );
        for &status in version.statuses() {
            assert_eq!(
                tickets["by_status"][status.name()],
                version.ticket_level(status).unwrap()
            );
        }
        let full_name = |status| match status {
            Inaccessible => "INACCESSIBLE",
            Full => "FULL",
            BlockTicking => "BLOCK_TICKING",
            EntityTicking => "ENTITY_TICKING",
        };
        for status in [Inaccessible, Full, BlockTicking, EntityTicking] {
            assert_eq!(
                tickets["by_full_status"][full_name(status)],
                status.ticket_level(version)
            );
        }
        let rows = tickets["ranges"].as_array().unwrap();
        for level in 0..=u8::MAX {
            let row = rows
                .iter()
                .rev()
                .find(|r| r[0].as_u64().unwrap() <= u64::from(level))
                .unwrap();
            let ceiling = version.generation_status(level);
            let full = FullChunkStatus::at_level(level);
            assert_eq!(row[1], ceiling.map_or("unloaded", ChunkStatus::name));
            assert_eq!(row[2], full_name(full));
            assert_eq!(row[3], ceiling.is_some());
            assert_eq!(row[4], full >= BlockTicking);
            assert_eq!(row[5], full >= EntityTicking);
        }
    }
}

#[test]
fn fresh_full_and_features_have_native_work_counts_and_local_layer_order() {
    use ChunkStatus::*;
    for (target, counts) in [
        (Features, [441, 441, 25, 25, 9, 9, 9, 1, 0, 0, 0, 0]),
        (Full, [529, 529, 49, 49, 25, 25, 25, 9, 9, 1, 1, 1]),
    ] {
        for (layer, expected) in ChunkStatus::ALL.into_iter().zip(counts) {
            let positions: Vec<_> = ChunkPyramid::Generation
                .step(target)
                .layer_radius(layer)
                .into_iter()
                .flat_map(|r| layer_positions(ChunkPos::new(-2, 3), r))
                .collect();
            assert_eq!(positions.len(), expected, "{target} {layer}");
            assert!(positions
                .windows(2)
                .all(|p| (p[0].x, p[0].z) < (p[1].x, p[1].z)));
        }
    }
}
