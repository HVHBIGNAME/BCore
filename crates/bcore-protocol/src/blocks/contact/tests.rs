use super::*;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn internal(version: ChunkStoreVersion, native: u32) -> u32 {
    match version {
        ChunkStoreVersion::V26_2 => native,
        ChunkStoreVersion::V26_3 => bcore_registry::remap_26_3_state_to_worldgen(native).unwrap(),
    }
}

#[test]
fn every_fluid_type_amount_source_and_sturdy_face_matches_the_native_state_order() {
    let env: Value = serde_json::from_slice(collision::ENVIRONMENT).unwrap();
    assert_eq!(env["schema"], "bcore.environment.v1");
    assert_eq!(env["repeat_matches"], true);
    assert_eq!(
        format!("{:x}", Sha256::digest(collision::ENVIRONMENT)),
        "f789dfe5a37cba4c8456d226a10e3fd23ba447a147aa0992f4789f51dda9120b"
    );
    for (version, size, suffocating) in [
        (
            ChunkStoreVersion::V26_2,
            bcore_registry::BLOCK_STATE_COUNT,
            2948,
        ),
        (
            ChunkStoreVersion::V26_3,
            bcore_registry::BLOCK_STATE_COUNT_26_3,
            3027,
        ),
    ] {
        let data = &env[version.minecraft()];
        let runs: Vec<(u32, u8)> = serde_json::from_value(data["predicates"].clone()).unwrap();
        let mut start = 0;
        let mut digest = Sha256::new();
        let mut count = 0;
        for (end, flags) in runs {
            for native in start..=end {
                let id = internal(version, native);
                let cell = collision::cell(version, id).unwrap();
                let info = catalog().info(id).unwrap();
                let kind = Fluid::from_id(info.fluid);
                assert_eq!(cell.fluid, kind.is_some(), "{version:?} {native}");
                assert_eq!(info.sturdy(Direction::Down), flags & 2 != 0);
                let source = kind.is_some_and(|(_, source)| source);
                digest.update([info.fluid as u8, info.fluid_amount, u8::from(source)]);
                count += usize::from(flags & 1 != 0);
            }
            start = end + 1;
        }
        assert_eq!((start as usize, count), (size, suffocating));
        assert_eq!(data["fluids_sha256"], format!("{:x}", digest.finalize()));
    }
}

#[test]
fn fluid_surfaces_follow_versioned_camera_rules_at_sources_flowing_blocks_and_ceilings() {
    let env: Value = serde_json::from_slice(collision::ENVIRONMENT).unwrap();
    for version in [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3] {
        let rows: Vec<(u32, u32, f32, f32)> =
            serde_json::from_value(env[version.minecraft()]["heights"].clone()).unwrap();
        assert_eq!(rows.len(), 192);
        let mut taller = 0;
        for (state, above, height, eyes) in rows {
            let sample =
                surface(version, internal(version, state), internal(version, above)).unwrap();
            assert_eq!((sample.height, sample.eye_height), (height, eyes));
            taller += usize::from(sample.eye_height > sample.height);
        }
        assert_eq!(
            taller,
            if version == ChunkStoreVersion::V26_3 {
                4
            } else {
                0
            }
        );
    }
}

#[test]
fn shallow_water_and_partial_opaque_shapes_use_the_intersection_not_just_the_cell() {
    let pos = BlockPos::new(-1, 64, -1);
    let at = |x, y| Aabb::at([x, y, -0.5], 0.6, 1.8);
    assert!(touches_fluid(at(-1.25, 64.10), pos, 1. / 9.));
    assert!(!touches_fluid(at(-1.25, 64.111), pos, 1. / 9.));
    assert!(!touches_fluid(at(-1.2999, 64.), pos, 1.));
    for v in [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3] {
        let cell = |name| collision::cell(v, catalog().default_state(name).unwrap()).unwrap();
        let eyes = |y| Aabb::at([-0.5, y, -0.5], 0.48, 1.0e-6);
        assert!(cell("stone").suffocates(pos, eyes(64.99)));
        assert!(cell("mud").suffocates(pos, eyes(64.8)));
        assert!(!cell("mud").suffocates(pos, eyes(64.9)));
        assert!(!cell("glass").suffocates(pos, eyes(64.5)));
        assert!(!cell("oak_leaves").suffocates(pos, eyes(64.5)));
    }
}
