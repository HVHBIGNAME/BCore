//! Paired JVM results from ItemDropReference, separate from gameplay_packets.
use std::io::Cursor;
use std::sync::OnceLock;

use bcore_worldgen::loot::LootEngine;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{entity, BlockPos, Drop, Position};
use crate::chunk_store::ChunkStoreVersion;
use crate::packet::read_frame;
use crate::protocol_26_3::translate_outbound_play_packet_26_2_to_26_3;

pub const VERSIONS: [ChunkStoreVersion; 2] = [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3];

pub fn oracle() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let bytes = include_bytes!("../../../data/item_drop_26_3.json");
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            "e4c8aa7ccfc14b6ff634fe08b59c9afc9581aef516e34afa44b4fa20480c1fce"
        );
        let data: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["schema"], "bcore.item-drop.v1");
        assert_eq!(data["repeat_matches"], true);
        assert_eq!(
            data["26.2"]["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256
        );
        assert_eq!(
            data["26.3"]["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256_26_3
        );
        assert_eq!(data["rules"]["LIFETIME"], super::ITEM_LIFETIME);
        data
    })
}

pub fn item(name: &str, count: i32) -> Drop {
    item_for(ChunkStoreVersion::V26_2, name, count)
}

pub fn item_for(version: ChunkStoreVersion, name: &str, count: i32) -> Drop {
    let key = format!("minecraft:{}", name.to_ascii_lowercase());
    let stack = LootEngine::vanilla_for(version.worldgen())
        .unwrap()
        .item_stack(&key, count)
        .unwrap();
    Drop::new(
        Position {
            x: -0.5,
            y: 65.25,
            z: 2.5,
        },
        [0.125, 0.2, -0.25],
        stack,
        10,
    )
}

pub fn floor(name: &str) -> impl Fn(BlockPos) -> Option<u32> + Copy {
    let state = bcore_worldgen::block_predicate::catalog()
        .default_state(&name.to_ascii_lowercase())
        .unwrap();
    move |pos| {
        Some(if pos.y < 65 {
            state
        } else {
            bcore_registry::block_state::AIR
        })
    }
}

#[test]
fn spawn_and_teleport_match_lpvec3_boundaries_and_exact_doubles() {
    let data = oracle();
    let vectors: Vec<[f64; 3]> =
        serde_json::from_value(data["rules"]["velocities"].clone()).unwrap();
    assert_eq!(vectors.len(), 28);
    let mut drop = item("bread", 3);
    for (i, motion) in vectors.into_iter().enumerate() {
        let id = 513 + i as i32;
        drop.entity.id = id;
        drop.uuid = (id as u128).to_be_bytes();
        drop.motion = motion;
        for (kind, packet) in [
            ("spawn", drop.pairing()),
            (
                "move",
                entity::encode_entity_teleport_moving(
                    id,
                    drop.entity.position,
                    motion,
                    0.,
                    0.,
                    true,
                ),
            ),
        ] {
            let (pid, body) = read_frame(&mut Cursor::new(packet)).unwrap();
            let mapped = translate_outbound_play_packet_26_2_to_26_3(pid, &body).unwrap();
            for (v, (pid, body)) in [("26.2", (pid, body)), ("26.3", mapped)] {
                let expected = &data[v]["packets"][format!("{kind}_{id}")];
                let hex: String = body.iter().map(|b| format!("{b:02x}")).collect();
                assert_eq!(expected[1], pid);
                assert_eq!(expected[2], hex, "{v} {kind} {id} {motion:?}");
            }
        }
    }
}
