use super::*;
use crate::blocks::{
    stack::{plain, plain_for},
    BlockOwner, GameAction,
};
use crate::chunk_store::{ChunkStore, ChunkStoreVersion};
use crate::gameplay::GameMode;
use crate::nbt::file;
use crate::world_state::{World, WorldError};
use bcore_registry::item;
use bcore_worldgen::loot::LootEngine;
use bcore_worldgen::structure::template::Nbt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;

mod recovery;

const OLD: ChunkStoreVersion = ChunkStoreVersion::V26_2;
const NEW: ChunkStoreVersion = ChunkStoreVersion::V26_3;
const SEED: i64 = -42;

fn oracle() -> Value {
    let bytes = include_bytes!("../../../data/player_data_26_3.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "2eed836903216e1ce2f14fb03dbf731a95f07f089c1672305cbdc103134142a8"
    );
    let data: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(data["schema"], "bcore.player-data.v1");
    assert_eq!(data["repeat_matches"], true);
    assert_eq!(
        data["26.2"]["jar_sha256"],
        bcore_registry::SERVER_JAR_SHA256
    );
    assert_eq!(
        data["26.3"]["jar_sha256"],
        bcore_registry::SERVER_JAR_SHA256_26_3
    );
    data["rules"].clone()
}

fn native_fields(value: &Value) -> Fields {
    let tag: Nbt = serde_json::from_value(value.clone()).unwrap();
    tag.compound().unwrap().clone()
}

#[test]
fn paired_jvm_uuid_fields_modes_food_inventory_and_hidden_effects() {
    let rules = oracle();
    assert_eq!(rules["directory"], "players/data");
    let names = rules["profiles"].as_object().unwrap();
    assert_eq!(names.len(), 6);
    for (name, expected) in names {
        assert_eq!(*expected, Key::offline(name).to_string());
    }
    let key = Key::offline("BCoreProbe");
    for version in [OLD, NEW] {
        for mode in [
            GameMode::Survival,
            GameMode::Adventure,
            GameMode::Creative,
            GameMode::Spectator,
        ] {
            let mut snapshot = Snapshot::default();
            snapshot.context.game_mode = mode;
            let mut tag = snapshot.encode(version, SEED, key).unwrap();
            assert_eq!(
                tag.get("UUID"),
                Some(&Nbt::IntArray(vec![
                    1713420996,
                    1973763754,
                    -1894742131,
                    -1482079753
                ]))
            );
            for (name, expected) in native_fields(&rules["modes"][mode.name()]) {
                assert_eq!(
                    tag.get(&name),
                    Some(&expected),
                    "{version:?} {mode:?} {name}"
                );
            }
            assert_eq!(tag.get("invulnerable_time").is_some(), version == NEW);
            for input in ["empty", "occupied"] {
                tag.compound_mut()
                    .unwrap()
                    .extend(native_fields(&rules[input]));
                let packed = file::encode(&tag).unwrap();
                let raw = file::read(&packed[..]).unwrap();
                let loaded = Snapshot::decode(&raw, version, SEED, key).unwrap();
                assert_eq!(loaded.encode(version, SEED, key).unwrap(), tag);
                assert_eq!(loaded.context.game_mode, mode);
                if input == "occupied" {
                    let inv = &loaded.inventory;
                    assert_eq!(inv.selected, 8);
                    assert_eq!(
                        inv.get(8).unwrap().persistent_patch()["minecraft:damage"],
                        41
                    );
                    assert_eq!(inv.get(40), plain_for(version, item::EGG, 13).as_ref());
                    for slot in (0..36).filter(|i| *i != 8) {
                        assert_eq!(
                            inv.get(slot),
                            plain_for(version, item::STONE, slot + 1).as_ref()
                        );
                    }
                } else {
                    assert_eq!(loaded.inventory, Inventory::default());
                }
            }
        }
    }
}

#[test]
fn private_cursor_merge_never_copies_window_contents_or_loses_overflow() {
    let plain = |id, n| plain_for(NEW, id, n);
    let key = Key::offline("Player_17");
    let mut inv = Inventory::default();
    for slot in 0..36 {
        inv.set(slot, plain(item::STONE, 64));
    }
    inv.set(7, plain(item::STONE, 62));
    inv.restore_cursor(plain(item::STONE, 9));
    inv.open_chest(
        bcore_worldgen::generation::ChestLayout::single(bcore_core::BlockPos::new(1, 50, 2)),
        vec![plain(item::DIAMOND_BLOCK, 4); 27].into(),
        1,
        false,
    );
    let detached = inv.detached();
    assert_eq!(detached.get(7), plain(item::STONE, 64).as_ref());
    assert_eq!(detached.cursor(), plain(item::STONE, 7).as_ref());
    assert_eq!(detached.window(), 0);
    assert_eq!(inv.window(), 1);
    assert_eq!(inv.cursor(), plain(item::STONE, 9).as_ref());
    let snapshot = Snapshot {
        inventory: detached.clone(),
        ..Default::default()
    };
    let tag = snapshot.encode(NEW, SEED, key).unwrap();
    let restored = Snapshot::decode(&tag, NEW, SEED, key).unwrap();
    assert_eq!(restored.inventory, detached);
    assert_eq!(restored.inventory.detached(), detached);
    assert_eq!(restored.inventory.get(40), None);
}

#[test]
fn every_supported_persistent_patch_and_environment_timer_round_trips() {
    let data: Value = serde_json::from_str(include_str!(
        "../../../../bcore-worldgen/tests/data/chest_loot_26_3.json"
    ))
    .unwrap();
    let mut saved = Snapshot::default();
    let key = Key::offline("Builder");
    saved.context.position = [-37.125, -55.25, 10.5];
    saved.context.rotation = [178.5, -43.25];
    saved.context.motion.velocity_y = -2.75;
    saved.context.motion.fall = 9.75;
    saved.context.motion.rise = 0.42;
    for v in [OLD, NEW] {
        let engine = LootEngine::vanilla_for(v.worldgen()).unwrap();
        for (slot, input) in data["samples"].as_object().unwrap().values().enumerate() {
            saved
                .inventory
                .set(slot as u8, engine.item_stack_from_json(input).unwrap());
        }
        let mut tag = saved.encode(v, SEED, key).unwrap();
        let fields = tag.compound_mut().unwrap();
        fields.extend([
            ("Air".into(), Nbt::Short(-19)),
            ("Fire".into(), Nbt::Short(i16::MAX)),
            ("TicksFrozen".into(), Nbt::Int(140)),
            ("XpLevel".into(), Nbt::Int(200)),
            ("XpP".into(), Nbt::Float(0.375)),
            ("XpTotal".into(), Nbt::Int(i32::MAX)),
            ("Health".into(), Nbt::Float(6.25)),
        ]);
        let extra = fields.get_mut("bcore").unwrap().compound_mut().unwrap();
        extra.insert("fire_ticks".into(), Nbt::Int(40_000));
        extra.insert("last_hit".into(), Nbt::Float(f32::MAX));
        extra.insert("age".into(), Nbt::Long(123456));
        let copy = Snapshot::decode(&tag, v, SEED, key).unwrap();
        assert_eq!(copy.encode(v, SEED, key).unwrap(), tag);
        assert_eq!(copy.inventory.content(), saved.inventory.content());
        assert_eq!(copy.context.position, saved.context.position);
        assert_eq!(copy.context.motion.fall, 9.75);
    }
}

#[test]
fn throw_rng_is_optional_on_old_profiles_and_must_fit_the_native_checkpoint() {
    let key = Key::offline("Builder");
    for version in [OLD, NEW] {
        let mut tag = Snapshot::default().encode(version, SEED, key).unwrap();
        let read = |tag: &Nbt| Snapshot::decode(tag, version, SEED, key);
        assert!(read(&tag).unwrap().context.drop_random.is_none());
        for (value, valid) in [
            (Nbt::Int(0), false),
            (Nbt::Long(0), true),
            (Nbt::Long((1 << 48) - 1), true),
            (Nbt::Long(-1), false),
            (Nbt::Long(1 << 48), false),
        ] {
            tag.compound_mut()
                .unwrap()
                .get_mut("bcore")
                .unwrap()
                .compound_mut()
                .unwrap()
                .insert("drop_random".into(), value);
            let result = read(&tag);
            assert_eq!(result.is_ok(), valid);
            if let Ok(loaded) = result {
                assert_eq!(loaded.encode(version, SEED, key).unwrap(), tag);
            }
        }
    }
}

#[test]
fn new_items_use_world_defaults_in_player_slots_offhand_and_saved_cursor() {
    let key = Key::offline("Builder");
    let engine = LootEngine::vanilla_for(NEW.worldgen()).unwrap();
    let mut snapshot = Snapshot::default();
    for (index, name, count) in [
        (0, "poplar_boat", 1),
        (9, "poplar_planks", 64),
        (40, "red_cushion", 16),
    ] {
        snapshot
            .inventory
            .set(index, Some(engine.item_stack(name, count).unwrap()));
    }
    snapshot
        .inventory
        .restore_cursor(Some(engine.item_stack("poplar_sign", 9).unwrap()));
    snapshot.inventory.take_dirty();
    let mut tag = snapshot.encode(NEW, SEED, key).unwrap();
    let loaded = Snapshot::decode(&tag, NEW, SEED, key).unwrap();
    assert_eq!(loaded.inventory, snapshot.inventory);
    assert!(loaded
        .inventory
        .get(0)
        .unwrap()
        .component("minecraft:attack_animation")
        .is_some());
    assert!(loaded
        .inventory
        .get(40)
        .unwrap()
        .component("minecraft:cushion/color")
        .is_some());
    assert!(loaded
        .inventory
        .cursor()
        .unwrap()
        .component("minecraft:sign_text_front")
        .is_some());
    assert!(loaded.encode(OLD, SEED, key).is_err());
    let mut too_many = snapshot.clone();
    too_many
        .inventory
        .set(40, Some(engine.item_stack("red_cushion", 17).unwrap()));
    assert!(too_many.encode(NEW, SEED, key).is_err());
    let old = Snapshot::default().encode(OLD, SEED, key).unwrap();
    let fields = tag.compound_mut().unwrap();
    fields.remove("invulnerable_time");
    for name in ["DataVersion", "bcore"] {
        fields.insert(name.into(), old.get(name).unwrap().clone());
    }
    assert!(Snapshot::decode(&tag, OLD, SEED, key).is_err());
}

#[test]
fn no_lossy_loading_of_wrong_identity_overflow_unknown_fields_or_duplicate_items() {
    let key = Key::offline("Builder");
    let mut tag = Snapshot::default().encode(NEW, SEED, key).unwrap();
    tag.compound_mut()
        .unwrap()
        .extend(native_fields(&oracle()["occupied"]));
    assert!(Snapshot::decode(&tag, NEW, SEED, key).is_ok());
    for (v, seed, who) in [
        (OLD, SEED, key),
        (NEW, 42, key),
        (NEW, SEED, Key::offline("builder")),
    ] {
        assert!(Snapshot::decode(&tag, v, seed, who).is_err());
    }
    let reject = |name: &str, value| {
        let mut bad = tag.clone();
        bad.compound_mut().unwrap().insert(name.into(), value);
        assert!(Snapshot::decode(&bad, NEW, SEED, key).is_err(), "{name}");
    };
    for (name, value) in [
        ("DataVersion", Nbt::Int(4903)),
        ("UUID", Nbt::IntArray(vec![1, 2, 3])),
        ("foreign", Nbt::Int(2)),
        ("Dimension", Nbt::String("minecraft:the_nether".into())),
        ("playerGameType", Nbt::Int(1)),
        ("OnGround", Nbt::Byte(2)),
        ("SelectedItemSlot", Nbt::Int(9)),
        ("Health", Nbt::Float(f32::NAN)),
        ("Air", Nbt::Short(-20)),
        ("Fire", Nbt::Short(-21)),
        ("TicksFrozen", Nbt::Int(141)),
        ("XpP", Nbt::Float(1.)),
        ("XpLevel", Nbt::Int(1_000_001)),
        ("foodTickTimer", Nbt::Int(80)),
        ("fall_distance", Nbt::Double(-0.01)),
        (
            "Motion",
            Nbt::List {
                element_type: 6,
                values: vec![Nbt::Double(f64::NAN); 3],
            },
        ),
        (
            "Pos",
            Nbt::List {
                element_type: 6,
                values: vec![Nbt::Double(40_000_000.); 3],
            },
        ),
    ] {
        reject(name, value);
    }
    let first = compound_list(tag.get("Inventory").unwrap()).unwrap()[0].clone();
    reject(
        "Inventory",
        Nbt::List {
            element_type: 10,
            values: vec![first.clone(), first.clone()],
        },
    );
    for (key, value) in [
        ("Slot", Nbt::Int(0)),
        ("Slot", Nbt::Byte(40)),
        ("count", Nbt::Int(65)),
        ("count", Nbt::Byte(1)),
        ("id", Nbt::String("minecraft:air".into())),
    ] {
        let mut item = first.clone();
        item.compound_mut().unwrap().insert(key.into(), value);
        reject(
            "Inventory",
            Nbt::List {
                element_type: 10,
                values: vec![item],
            },
        );
    }
    let effect = compound_list(tag.get("active_effects").unwrap()).unwrap()[0].clone();
    reject(
        "active_effects",
        Nbt::List {
            element_type: 10,
            values: vec![effect.clone(), effect.clone()],
        },
    );
    for (key, value) in [
        ("duration", Nbt::Int(0)),
        ("amplifier", Nbt::Byte(0)),
        ("show_particles", Nbt::Byte(1)),
        ("id", Nbt::String("invalid".into())),
    ] {
        let mut corrupt = effect.clone();
        corrupt.compound_mut().unwrap().insert(key.into(), value);
        reject(
            "active_effects",
            Nbt::List {
                element_type: 10,
                values: vec![corrupt],
            },
        );
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let suffix = u128::from_be_bytes(*ServerState::default().session_id());
        let root = std::env::temp_dir()
            .join("opencode")
            .join(format!("bcore-profile-{suffix:032x}"));
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn failed_world_write_keeps_the_prior_profile_and_removes_only_our_temp() {
    let plain = |id, n| plain_for(NEW, id, n);
    let dir = Scratch::new();
    let store = ChunkStore::at_26_3(&dir.0);
    store.prepare_world(SEED).unwrap();
    let key = Key::offline("Builder");
    let path = dir.0.join("players/data").join(format!("{key}.dat"));
    let mut batch = SaveProfiles::default();
    batch.0.insert(key, Arc::new(Snapshot::default()));
    batch.write_with(Some(&store), SEED, |_| Ok(())).unwrap();
    let saved = fs::read(&path).unwrap();
    let mut changed = Snapshot::default();
    changed.inventory.set(7, plain(item::BREAD, 18));
    batch.0.insert(key, Arc::new(changed));
    let result = batch.write_with(Some(&store), SEED, |save| {
        assert_eq!(fs::read(&path).unwrap(), saved);
        save.chunk(4, 2, &crate::chunk::ChunkColumn::flat())?;
        Err(WorldError::Mutation("failed BCC save"))
    });
    assert!(matches!(
        result,
        Err(WorldError::Mutation("failed BCC save"))
    ));
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    assert!(!store.contains(4, 2));
    batch.write_with(Some(&store), SEED, |_| Ok(())).unwrap();
    assert_eq!(
        storage::read(&store, SEED, key)
            .unwrap()
            .unwrap()
            .inventory
            .get(7),
        plain(item::BREAD, 18).as_ref()
    );
    for bytes in [
        b"corrupt".to_vec(),
        file::encode(&Snapshot::default().encode(OLD, SEED, key).unwrap()).unwrap(),
    ] {
        fs::write(&path, &bytes).unwrap();
        assert!(storage::read(&store, SEED, key).is_err());
        assert!(matches!(
            batch.write_with(Some(&store), SEED, |_| panic!("chunks must not be written")),
            Err(WorldError::PlayerData(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn last_disconnected_revision_survives_older_completion_and_an_aborted_login() {
    let plain = |id, n| plain_for(NEW, id, n);
    let dir = Scratch::new();
    let store = ChunkStore::at_26_3(&dir.0);
    let server = ServerState::with_world(World::open(SEED, store.clone()).unwrap());
    let name = "Builder";
    let key = Key::offline(name);
    let view = PlayerView::new(0., 65., 0.);
    let login = Login::reserve(&server, name).unwrap();
    assert!(Login::reserve(&server, name).is_err());
    let player = login.register([1; 16], &view);
    assert!(Login::reserve(&server, name).is_err());
    let mut inventories = BTreeMap::from([(player.id, Inventory::default())]);
    let profiles = &server.profiles;
    let old = profiles.batch(&inventories, &BTreeSet::new(), true);
    inventories
        .get_mut(&player.id)
        .unwrap()
        .set(2, plain(item::BREAD, 3));
    server.leave(player.id);
    assert_eq!(profiles.retire(&inventories), [player.id]);
    let disconnect = profiles.batch(&inventories, &BTreeSet::new(), false);
    assert_eq!(
        disconnect.0[&key].inventory.get(2),
        plain(item::BREAD, 3).as_ref()
    );
    old.write_with(Some(&store), SEED, |_| Ok(())).unwrap();
    profiles.saved(&old);
    drop(Login::reserve(&server, name).unwrap());
    let login = Login::reserve(&server, name).unwrap();
    assert_eq!(
        login.saved.as_ref().unwrap().inventory.get(2),
        plain(item::BREAD, 3).as_ref()
    );
    let second = login.register([2; 16], &view);
    server.leave(second.id);
    assert_eq!(profiles.retire(&inventories), [second.id]);
    profiles.saved(&disconnect);
    let newest = profiles.batch(&inventories, &BTreeSet::new(), false);
    assert_eq!(
        newest.0[&key].inventory.get(2),
        plain(item::BREAD, 3).as_ref()
    );
    newest.write_with(Some(&store), SEED, |_| Ok(())).unwrap();
    profiles.saved(&newest);
    assert!(profiles
        .batch(&inventories, &BTreeSet::new(), false)
        .is_empty());
    let login = Login::reserve(&server, name).unwrap();
    assert_eq!(
        login.saved.as_ref().unwrap().inventory.get(2),
        plain(item::BREAD, 3).as_ref()
    );
}

#[test]
fn transient_slots_and_worlds_are_isolated_and_reconnect_needs_new_delivery() {
    let server = ServerState::default();
    let mut owner = BlockOwner::new(&server).unwrap();
    let mut view = PlayerView::new(0., 65., 0.);
    view.expect_teleport(1);
    let login = Login::reserve(&server, "Builder").unwrap();
    let player = login.register([8; 16], &view);
    player.publish_delivery(0, &[(0, 0)].into());
    let mut ctx = player.context();
    ctx.position = [7., 68., -4.];
    ctx.player_loaded = true;
    ctx.pending_teleport = None;
    ctx.next_teleport = 44;
    player.publish_context(ctx);
    owner
        .inventories
        .entry(player.id)
        .or_default()
        .set(40, plain(item::EGG, 5));
    server.leave(player.id);
    owner.tick(&server).unwrap();
    assert!(!owner.inventories.contains_key(&player.id));
    let other = ServerState::default();
    assert!(Login::reserve(&other, "Builder").unwrap().saved.is_none());
    assert!(Login::reserve(&server, "builder").unwrap().saved.is_none());
    let rejoined = Login::reserve(&server, "Builder").unwrap();
    let ctx = &rejoined.saved.as_ref().unwrap().context;
    assert_eq!(ctx.position, [7., 68., -4.]);
    assert!(ctx.loaded.is_empty());
    assert!(!ctx.player_loaded);
    let next = rejoined.register([9; 16], &view);
    let completion = server
        .blocks
        .submit(&server, &next, GameAction::Loaded)
        .unwrap();
    owner.tick(&server).unwrap();
    completion.try_recv().unwrap().unwrap();
    assert_eq!(
        owner.inventories[&next.id].get(40),
        plain(item::EGG, 5).as_ref()
    );
    assert!(!next.context().ready());
    assert_eq!(next.context().next_teleport, 2);
}
