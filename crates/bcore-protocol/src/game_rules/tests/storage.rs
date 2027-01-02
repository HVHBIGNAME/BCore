use std::fs;

use bcore_worldgen::structure::template::Nbt;

use super::*;
use crate::chunk_store::{ChunkStore, SaveBatch};
use crate::nbt::file;

const SEED: i64 = -42;

struct Scratch(ChunkStore);

impl Scratch {
    fn new(version: ChunkStoreVersion) -> Self {
        let name = format!("bcore-rules-{:x?}", crate::shared::new_uuid());
        let store =
            ChunkStore::at_version(std::env::temp_dir().join("opencode").join(name), version);
        store.prepare_world(SEED).unwrap();
        Self(store)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.root()).unwrap();
    }
}

fn custom() -> SettingsSnapshot {
    let mut snapshot = SettingsSnapshot {
        clock: WorldClock {
            game_time: 520,
            overworld_time: 18000,
            end_time: 78,
        },
        difficulty: Difficulty::Normal,
        ..Default::default()
    };
    for (key, value) in [
        (Rule::FireDamage, 0),
        (Rule::KeepInventory, 1),
        (Rule::RandomTickSpeed, 0),
        (Rule::FireSpreadRadiusAroundPlayer, -1),
    ] {
        snapshot.values.set(key, value);
    }
    snapshot
}

#[test]
fn both_native_tag_sets_round_trip_with_strict_identity_and_clock_types() {
    for version in VERSIONS {
        for (key, snapshot) in [
            ("defaults", SettingsSnapshot::default()),
            ("custom", custom()),
        ] {
            let expected: Nbt =
                serde_json::from_value(capture()["rules"]["saved"][key].clone()).unwrap();
            let bytes = snapshot.encode(version, SEED).unwrap();
            let actual = file::read(bytes.as_slice()).unwrap();
            assert_eq!(expected.get("data"), actual.get("data"));
            assert_eq!(
                SettingsSnapshot::decode(&bytes, version, SEED).unwrap(),
                snapshot
            );
        }
    }
}

#[test]
fn weather_restarts_match_java_and_older_files_default_to_clear() {
    let fixture: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../../data/weather_26_3.json")).unwrap();
    for version in VERSIONS {
        let decode = |bytes: &[u8]| SettingsSnapshot::decode(bytes, version, SEED);
        let bytes = custom().encode(version, SEED).unwrap();
        let mut root = file::read(bytes.as_slice()).unwrap();
        root.compound_mut()
            .unwrap()
            .get_mut("bcore")
            .unwrap()
            .compound_mut()
            .unwrap()
            .remove("weather");
        assert_eq!(decode(&file::encode(&root).unwrap()).unwrap(), custom());
        for row in fixture["rules"]["restarts"].as_array().unwrap() {
            let mut snapshot = custom();
            let weather = &mut snapshot.weather;
            weather.rain = 75;
            weather.thunder = 75;
            weather.raining = row[3].as_bool().unwrap();
            weather.thundering = row[4].as_bool().unwrap();
            weather.rain_level = 0.4;
            weather.thunder_level = 0.6;
            weather.rng = Some((1 << 48) - 1);
            let saved = decode(&snapshot.encode(version, SEED).unwrap())
                .unwrap()
                .weather;
            assert_eq!(saved.rng, snapshot.weather.rng);
            assert_eq!(
                serde_json::json!([
                    saved.clear,
                    saved.rain,
                    saved.thunder,
                    saved.raining,
                    saved.thundering,
                    saved.rain_level.to_bits(),
                    saved.thunder_level.to_bits()
                ]),
                *row
            );
        }
        let mut invalid = custom();
        invalid.weather.rng = Some(1 << 48);
        assert!(decode(&invalid.encode(version, SEED).unwrap()).is_err());
        invalid.weather.rng = None;
        invalid.weather.thunder = -1;
        assert!(decode(&invalid.encode(version, SEED).unwrap()).is_err());
    }
}

#[test]
fn admission_and_saving_reject_invalid_settings_without_replacing_them() {
    for version in VERSIONS {
        let dir = Scratch::new(version);
        let store = &dir.0;
        let path = store.root().join("bcore-game-rules.dat");
        let foreign = VERSIONS.into_iter().find(|&v| v != version).unwrap();
        let bytes = custom().encode(version, SEED).unwrap();
        let reject = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            assert!(World::open(SEED, store.clone()).is_err());
            let mut save = SaveBatch::begin(store, SEED).unwrap();
            assert!(save.settings(&custom()).is_err());
            drop(save);
            assert_eq!(fs::read(&path).unwrap(), bytes);
        };
        reject(&custom().encode(foreign, SEED).unwrap());
        reject(&custom().encode(version, SEED + 1).unwrap());
        reject(&bytes[..bytes.len() - 2]);
        reject(&[0; 65537]);
        for (group, key, tag) in [
            ("bcore", "registry", Some(Nbt::ByteArray(vec![0; 32]))),
            ("bcore", "schema", Some(Nbt::Int(2))),
            ("bcore", "difficulty", Some(Nbt::Byte(4))),
            ("bcore", "game_time", Some(Nbt::Long(-1))),
            ("bcore", "end_time", Some(Nbt::Long(521))),
            ("bcore", "overworld_time", Some(Nbt::Int(1000))),
            ("bcore", "unknown", Some(Nbt::Byte(1))),
            ("data", Rule::KeepInventory.key(), Some(Nbt::Byte(2))),
            ("data", Rule::KeepInventory.key(), Some(Nbt::Int(1))),
            ("data", Rule::KeepInventory.key(), None),
            ("data", Rule::RandomTickSpeed.key(), Some(Nbt::Byte(3))),
            ("data", Rule::RandomTickSpeed.key(), Some(Nbt::Int(-1))),
            (
                "data",
                Rule::MaxSnowAccumulationHeight.key(),
                Some(Nbt::Int(9)),
            ),
            ("data", "minecraft:unknown", Some(Nbt::Byte(1))),
        ] {
            let mut tag_root = file::read(bytes.as_slice()).unwrap();
            let fields = tag_root
                .compound_mut()
                .unwrap()
                .get_mut(group)
                .unwrap()
                .compound_mut()
                .unwrap();
            if let Some(value) = tag {
                fields.insert(key.into(), value);
            } else {
                fields.remove(key).unwrap();
            }
            reject(&file::encode(&tag_root).unwrap());
        }
    }
}

#[test]
fn updates_during_one_save_survive_shutdown_and_both_world_admission_paths() {
    for version in VERSIONS {
        let dir = Scratch::new(version);
        let store = &dir.0;
        let server = ServerState::with_world(World::open(SEED, store.clone()).unwrap());
        let mut owner = BlockOwner::new(&server).unwrap();
        set(&server, Rule::KeepInventory, true);
        server.set_difficulty(Difficulty::Hard);
        owner.tick(&server).unwrap();
        set(&server, Rule::KeepInventory, false);
        set(&server, Rule::AdvanceTime, false);
        server.set_day_time(18000);
        server.tick_clock();
        owner.finish(&server).unwrap();
        assert!(server.world().settings().snapshot(true).is_none());
        let low = World::with_store(SEED, store.clone());
        low.prepare_store().unwrap();
        for world in [World::open(SEED, store.clone()).unwrap(), low] {
            let restart = ServerState::with_world(world);
            assert_eq!(restart.difficulty(), Difficulty::Hard);
            assert!(!restart.rule(Rule::KeepInventory));
            assert!(!restart.rule(Rule::AdvanceTime));
            assert_eq!(restart.clock_snapshot(), server.clock_snapshot());
            restart.tick_clock();
            assert_eq!(restart.clock_snapshot().overworld_time, 18000);
            restart.world().prepare_store().unwrap();
            assert_eq!(restart.clock_snapshot().game_time, 2);
        }
    }
}
