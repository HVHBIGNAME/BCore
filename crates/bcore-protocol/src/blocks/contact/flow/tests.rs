use super::*;
use bcore_registry::block_state::{STONE, WATER};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

pub(in crate::blocks) fn capture(v: ChunkStoreVersion) -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let raw = include_bytes!("../../../../data/item_flow_26_3.json");
        assert_eq!(
            format!("{:x}", Sha256::digest(raw)),
            "fd10f2e331aa5e0d0edcb8ac489e5d9505e9cdf3a21ffad76e5d732a4bb1e619"
        );
        let value: Value = serde_json::from_slice(raw).unwrap();
        assert_eq!(value["schema"], "bcore.item-flow.v1");
        assert_eq!(value["repeat_matches"], true);
        assert_eq!(
            value["26.2"]["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256
        );
        assert_eq!(
            value["26.3"]["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256_26_3
        );
        value
    });
    &data[v.minecraft()]
}

fn internal(v: ChunkStoreVersion, id: u32) -> u32 {
    match v {
        ChunkStoreVersion::V26_2 => id,
        ChunkStoreVersion::V26_3 => bcore_registry::remap_26_3_state_to_worldgen(id).unwrap(),
    }
}

pub(in crate::blocks) fn terrain(
    v: ChunkStoreVersion,
    blocks: &Value,
) -> impl Fn(BlockPos) -> Option<u32> {
    let rows: Vec<(i32, i32, i32, u32)> = serde_json::from_value(blocks.clone()).unwrap();
    let cells: std::collections::HashMap<_, _> = rows
        .into_iter()
        .map(|(x, y, z, id)| (BlockPos::new(x, y, z), internal(v, id)))
        .collect();
    move |p| {
        Some(
            cells
                .get(&p)
                .copied()
                .unwrap_or(if p.y < 65 { STONE } else { AIR }),
        )
    }
}

const VERSIONS: [ChunkStoreVersion; 2] = [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3];

#[test]
fn every_flow_barrier_falling_state_and_horizontal_face_matches_native_order() {
    for (v, size) in VERSIONS.into_iter().zip([
        bcore_registry::BLOCK_STATE_COUNT,
        bcore_registry::BLOCK_STATE_COUNT_26_3,
    ]) {
        let properties = &capture(v)["properties"];
        assert_eq!(properties["states"], size);
        let mut hash = Sha256::new();
        let mut blocked = 0;
        let mut falls = Vec::new();
        for native in 0..size as u32 {
            let id = internal(v, native);
            let info = catalog().info(id).unwrap();
            let mut flags = u8::from(barrier(v, id, info));
            blocked += usize::from(flags);
            if falling(id, info) {
                falls.push(native);
                flags |= 2;
            }
            for (n, face) in Direction::HORIZONTAL.into_iter().enumerate() {
                flags |= u8::from(wall(id, info, face)) << (n + 2);
            }
            hash.update([flags]);
        }
        assert_eq!(properties["falling"], serde_json::json!(falls));
        assert_eq!(properties["barriers"], blocked);
        assert_eq!(properties["sha256"], format!("{:x}", hash.finalize()));
    }
}

#[test]
fn native_flow_vectors_cover_levels_ledges_grates_and_ice() {
    let offsets = [
        (0, 0, 0),
        (1, 0, 0),
        (1, -1, 0),
        (1, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
    ];
    for v in VERSIONS {
        let rows = capture(v)["vectors"].as_array().unwrap();
        assert_eq!(rows.len(), 531);
        for row in rows {
            let (states, expected): ([u32; 7], [f64; 3]) =
                serde_json::from_value(row.clone()).unwrap();
            let ids = states.map(|id| internal(v, id));
            let block = |p: BlockPos| {
                Some(
                    offsets
                        .iter()
                        .position(|&off| off == (p.x, p.y, p.z))
                        .map_or(AIR, |i| ids[i]),
                )
            };
            let actual = gradient(v, BlockPos::ZERO, ids[0], block).unwrap();
            for (a, b) in actual.into_iter().zip(expected) {
                assert!((a - b).abs() < 1e-15, "{v:?} {actual:?} vs {row}");
            }
        }
    }
}

#[test]
fn a_missing_diagonal_column_suppresses_the_whole_fluid_sample() {
    let body = Aabb::at([-0.5, 65.25, -0.5], 0.25, 0.25);
    let cells = |p: BlockPos| {
        Some(match (p.x, p.y, p.z) {
            (-1, 65, -1) => WATER,
            (0, 65, -1) => WATER + 1,
            (_, 64, _) => STONE,
            _ => AIR,
        })
    };
    for v in VERSIONS {
        let loaded = sample(body, v, cells).unwrap();
        assert_eq!(loaded.push_item([0.; 3]), [0.014, 0., 0.]);
        let missing = sample(
            body,
            v,
            |p| if p.x >= 0 && p.z >= 0 { None } else { cells(p) },
        )
        .unwrap();
        assert_eq!(missing.depth, [0.; 2]);
        assert_eq!(missing.push_item([0.; 3]), [0.; 3]);
        assert!(sample(body, v, |_| None).is_none());
    }
}
