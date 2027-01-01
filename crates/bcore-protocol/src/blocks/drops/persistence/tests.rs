use super::*;
use crate::blocks::drops::native::{item, item_for, oracle, VERSIONS};
use crate::blocks::BlockOwner;
use crate::chunk::ChunkColumn;
use crate::chunk_store::{ChunkStore, SaveBatch};
use crate::shared::ServerState;
use std::fs;

const SEED: i64 = -42;

struct Scratch(ChunkStore);

impl Scratch {
    fn new(version: ChunkStoreVersion) -> Self {
        let suffix = u128::from_be_bytes(crate::shared::new_uuid());
        let root = std::env::temp_dir()
            .join("opencode")
            .join(format!("bcore-drops-{suffix:032x}"));
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        fs::create_dir(&root).unwrap();
        let store = ChunkStore::at_version(root, version);
        store.prepare_world(SEED).unwrap();
        Self(store)
    }
}

impl std::ops::Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.root()).unwrap();
    }
}

fn save(store: &ChunkStore, drops: &Drops) {
    let mut batch = SaveBatch::begin(store, SEED).unwrap();
    batch.drops(&drops.snapshot(true).unwrap()).unwrap();
    batch.commit().unwrap();
}

#[test]
fn both_versions_round_trip_the_native_typed_tags_without_allocating_session_state() {
    let samples: Vec<Nbt> = serde_json::from_value(oracle()["rules"]["saves"].clone()).unwrap();
    assert_eq!(samples.len(), 4);
    for version in VERSIONS {
        let mut drops = Drops::default();
        for sample in &samples {
            let mut drop = SavedItem::read(version, sample).unwrap().spawn();
            drop.viewers.insert(81, 63);
            drop.ticks = 122;
            drops.add(drop);
        }
        let bytes = drops
            .snapshot(false)
            .unwrap()
            .encode(version, SEED)
            .unwrap();
        let decoded = DropSnapshot::decode(&bytes, version, SEED).unwrap();
        assert_eq!(decoded.encode(version, SEED).unwrap(), bytes);
        for ((saved, tag), original) in decoded.0.into_iter().zip(&samples).zip(&drops.items) {
            assert_eq!(&saved.tag(version).unwrap(), tag);
            let restored = saved.spawn();
            assert_eq!(restored.uuid, original.uuid);
            assert_ne!(restored.entity.id, original.entity.id);
            assert!(restored.viewers.is_empty() && restored.waiting_for_chunk);
            assert_eq!(restored.ticks, 0);
            assert_eq!(restored.stack, original.stack);
        }
    }
}

#[test]
fn damaged_entities_round_trip_the_java_tags_and_resume_after_loading() {
    let data: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../../../data/item_damage_26_3.json")).unwrap();
    let samples: Vec<Nbt> = serde_json::from_value(data["rules"]["saves"].clone()).unwrap();
    assert_eq!(samples.len(), 6);
    for v in VERSIONS {
        let mut drops = Drops::default();
        for tag in &samples {
            let saved = SavedItem::read(v, tag).unwrap();
            let restored = saved.spawn();
            assert!(restored.waiting_for_chunk && restored.first_tick);
            assert!(!restored.burning && restored.last_move.is_none());
            drops.add(restored);
        }
        let bytes = drops.snapshot(true).unwrap().encode(v, SEED).unwrap();
        let after = DropSnapshot::decode(&bytes, v, SEED).unwrap();
        for (saved, tag) in after.0.iter().zip(&samples) {
            assert_eq!(&saved.tag(v).unwrap(), tag);
        }
        let mut burned = after.0.into_iter().nth(3).unwrap().spawn();
        assert_eq!((burned.condition.fire, burned.condition.health), (300, 1));
        burned.waiting_for_chunk = false;
        assert!(!burned.advance(v, crate::blocks::drops::native::floor("stone")));
        assert!(!burned.alive() && !burned.can_merge());
    }
}

#[test]
fn native_item_flow_saves_resume_in_the_middle_of_each_channel() {
    use crate::blocks::contact::flow::tests::{capture, terrain};
    for version in VERSIONS {
        let data = capture(version);
        let tags: Vec<Nbt> = serde_json::from_value(data["saves"].clone()).unwrap();
        assert_eq!(tags.len(), 2);
        for (name, tag) in ["WATER/channel", "LAVA/channel"].into_iter().zip(tags) {
            let path = data["paths"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == name)
                .unwrap();
            let mut item = SavedItem::read(version, &tag).unwrap().spawn();
            assert_eq!(SavedItem::capture(&item).tag(version).unwrap(), tag);
            item.waiting_for_chunk = false;
            let block = terrain(version, &path["cells"]);
            for n in 5..12 {
                item.advance(version, &block);
                item.entity.age += 1;
                let p = item.entity.position;
                for (index, actual) in [[p.x, p.y, p.z], item.motion].into_iter().enumerate() {
                    let expected: [f64; 3] =
                        serde_json::from_value(path["ticks"][n][index].clone()).unwrap();
                    assert!(
                        actual
                            .into_iter()
                            .zip(expected)
                            .all(|(a, b)| (a - b).abs() <= 1e-12),
                        "{name}, {n}: {actual:?} vs {expected:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn player_drop_nbt_preserves_offline_thrower_without_restricting_pickup() {
    let data: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../../../data/player_drop_26_3.json")).unwrap();
    let tags: Vec<Nbt> = serde_json::from_value(data["rules"]["saves"].clone()).unwrap();
    assert_eq!(tags.len(), 6);
    for v in VERSIONS {
        let mut drops = Drops::default();
        for (i, tag) in tags.iter().enumerate() {
            let item = SavedItem::read(v, tag).unwrap().spawn();
            assert_eq!(item.thrower.is_some(), i % 3 == 0);
            assert!(item.entity.owner.is_none());
            drops.add(item);
        }
        let raw = drops.snapshot(true).unwrap().encode(v, SEED).unwrap();
        let decoded = DropSnapshot::decode(&raw, v, SEED).unwrap();
        for (item, tag) in decoded.0.iter().zip(&tags) {
            assert_eq!(&item.tag(v).unwrap(), tag);
        }
    }
}

#[test]
fn admission_rejects_timer_overflow_wrong_types_invalid_stacks_and_duplicate_uuids() {
    let [old, new] = VERSIONS;
    let mut drops = Drops::default();
    drops.add(item_for(new, "bread", 3));
    let bytes = drops.snapshot(false).unwrap().encode(new, SEED).unwrap();
    assert!(DropSnapshot::decode(&bytes, old, SEED).is_err());
    assert!(DropSnapshot::decode(&bytes, new, SEED + 1).is_err());
    let raw = file::read(&bytes[..]).unwrap();
    let sample = compound_list(raw.get("Entities").unwrap()).unwrap()[0].clone();
    let reject = |list: Vec<Nbt>| {
        let mut root = raw.clone();
        root.compound_mut().unwrap().insert(
            "Entities".into(),
            Nbt::List {
                element_type: 10,
                values: list,
            },
        );
        assert!(DropSnapshot::decode(&file::encode(&root).unwrap(), new, SEED).is_err());
    };
    reject(vec![sample.clone(); 2]);
    reject(vec![sample.clone(); DROP_LIMIT + 1]);
    for (key, bad) in [
        ("Age", Nbt::Short(-1)),
        ("Age", Nbt::Short(6000)),
        ("Age", Nbt::Int(1)),
        ("PickupDelay", Nbt::Short(-1)),
        ("PickupDelay", Nbt::Short(41)),
        ("Motion", doubles([0., f64::NAN, 0.])),
        ("Motion", doubles([0., 0., -4.1])),
        ("Pos", doubles([0., 0., f64::INFINITY])),
        ("Pos", doubles([0., -129., 0.])),
        ("Pos", doubles([-30_000_001., 0., 0.])),
        ("UUID", Nbt::IntArray(vec![0; 3])),
        ("UUID", Nbt::IntArray(vec![0; 4])),
        ("Thrower", Nbt::String("Builder".into())),
        ("Thrower", Nbt::IntArray(vec![0; 3])),
        ("Thrower", Nbt::IntArray(vec![0; 4])),
        ("Thrower", sample.get("UUID").unwrap().clone()),
        ("OnGround", Nbt::Byte(2)),
        ("fall_distance", Nbt::Double(-1.)),
        ("Item", Nbt::Compound(Fields::default())),
        ("Health", Nbt::Short(0)),
        ("Health", Nbt::Short(6)),
        ("Health", Nbt::Int(5)),
        ("Fire", Nbt::Short(-1)),
        ("Fire", Nbt::Short(301)),
        ("Fire", Nbt::Int(160)),
        ("TicksFrozen", Nbt::Short(3)),
        ("TicksFrozen", Nbt::Int(-1)),
        ("TicksFrozen", Nbt::Int(0)),
        ("TicksFrozen", Nbt::Int(141)),
        ("id", Nbt::String("minecraft:arrow".into())),
        ("unknown", Nbt::Int(1)),
    ] {
        let mut tag = sample.clone();
        tag.compound_mut().unwrap().insert(key.into(), bad);
        reject(vec![tag]);
    }
    for count in [0, 65] {
        let mut tag = sample.clone();
        tag.compound_mut()
            .unwrap()
            .get_mut("Item")
            .unwrap()
            .compound_mut()
            .unwrap()
            .insert("count".into(), Nbt::Int(count));
        reject(vec![tag]);
    }
    let mut corrupt = raw.clone();
    corrupt
        .compound_mut()
        .unwrap()
        .get_mut("bcore")
        .unwrap()
        .compound_mut()
        .unwrap()
        .insert("registry".into(), Nbt::ByteArray(vec![0; 32]));
    assert!(DropSnapshot::decode(&file::encode(&corrupt).unwrap(), new, SEED).is_err());
}

#[test]
fn catalog_only_drops_survive_reload_and_foreign_or_oversized_stacks_fail_closed() {
    let [old, new] = VERSIONS;
    let mut drops = Drops::default();
    for (name, count) in [
        ("poplar_chest_boat", 1),
        ("white_cushion", 16),
        ("poplar_wood", 64),
    ] {
        drops.add(item_for(new, name, count));
    }
    let snapshot = drops.snapshot(false).unwrap();
    let bytes = snapshot.encode(new, SEED).unwrap();
    let copy = DropSnapshot::decode(&bytes, new, SEED).unwrap();
    assert_eq!(copy.0.len(), 3);
    for (restored, original) in copy.0.iter().zip(&drops.items) {
        assert_eq!(restored.uuid, original.uuid);
        assert_eq!(restored.stack, original.stack);
        let tag = restored.tag(new).unwrap();
        assert!(SavedItem::read(old, &tag).is_err());
    }
    assert!(copy.encode(old, SEED).is_err());
    drops.add(item_for(new, "poplar_chest_boat", 2));
    assert!(drops.snapshot(false).unwrap().encode(new, SEED).is_err());
    let mut old_file = file::read(&DropSnapshot::default().encode(old, SEED).unwrap()[..]).unwrap();
    let foreign = file::read(&bytes[..])
        .unwrap()
        .get("Entities")
        .unwrap()
        .clone();
    old_file
        .compound_mut()
        .unwrap()
        .insert("Entities".into(), foreign);
    assert!(DropSnapshot::decode(&file::encode(&old_file).unwrap(), old, SEED).is_err());
}

#[test]
fn invalid_or_foreign_item_file_blocks_world_open_and_cannot_be_replaced() {
    let [old, new] = VERSIONS;
    let dir = Scratch::new(new);
    let store = &dir.0;
    let path = store.root().join("bcore-items.dat");
    let valid = DropSnapshot::default();
    for bytes in [
        vec![31, 139, 8],
        valid.encode(old, SEED).unwrap(),
        valid.encode(new, SEED + 1).unwrap(),
    ] {
        fs::write(&path, &bytes).unwrap();
        assert!(World::open(SEED, store.clone()).is_err());
        let mut save = SaveBatch::begin(store, SEED).unwrap();
        save.chunk(0, 0, &ChunkColumn::flat()).unwrap();
        assert!(save.drops(&valid).is_err());
        drop(save);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(!store.contains(0, 0));
    }
    fs::remove_file(&path).unwrap();
    #[cfg(unix)]
    {
        let target = store.root().join("untouched");
        let bytes = valid.encode(new, SEED).unwrap();
        fs::write(&target, &bytes).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(World::open(SEED, store.clone()).is_err());
        assert_eq!(fs::read(target).unwrap(), bytes);
    }
}

#[test]
fn motion_checkpoints_coalesce_and_never_clear_a_later_change_to_an_empty_list() {
    let mut drops = Drops::default();
    assert!(drops.snapshot(true).is_none());
    drops.add(item("egg", 3));
    let first = drops.snapshot(false).unwrap();
    drops.submitted();
    drops.elapsed = MOTION_SAVE_INTERVAL - 1;
    assert!(drops.snapshot(false).is_none());
    assert!(drops.snapshot(true).is_some());
    drops.elapsed += 1;
    assert!(drops.snapshot(false).is_some());
    drops.submitted();
    drops.save_failed();
    assert!(drops.snapshot(false).is_some());
    drops.submitted();
    drops.items[0].entity.age = ITEM_LIFETIME - 1;
    let server = ServerState::default();
    drops.tick(&server, &server.world().blocks(), &mut Default::default());
    assert!(drops.is_empty());
    assert_eq!(first.0[0].age, 0);
    assert!(drops.snapshot(false).unwrap().0.is_empty());
}

#[test]
fn dormant_items_resume_without_generating_terrain_then_despawn_durably() {
    for version in VERSIONS {
        let dir = Scratch::new(version);
        let store = &dir.0;
        let mut drops = Drops::default();
        let mut drop = item_for(version, "bread", 3);
        let uuid = drop.uuid;
        drop.entity.age = ITEM_LIFETIME - 2;
        drop.fall = 7.5;
        drop.grounded = true;
        drops.add(drop);
        save(store, &drops);
        store.save(-1, 0, &ChunkColumn::flat()).unwrap();
        let world = World::open(SEED, store.clone()).unwrap();
        let server = ServerState::with_world(world.clone());
        let mut owner = BlockOwner::new(&server).unwrap();
        for _ in 0..250 {
            owner.tick(&server).unwrap();
        }
        assert_eq!(owner.drops.items[0].uuid, uuid);
        assert_eq!(owner.drops.items[0].delay, 10);
        assert_eq!(owner.drops.items[0].fall, 7.5);
        assert!(owner.drops.items[0].grounded);
        assert!(world.generation_progress(-1, 0).unwrap().is_none());
        assert!(owner.drops.snapshot(true).is_none());
        world.try_chunk_payload(-1, 0).unwrap();
        owner.tick(&server).unwrap();
        assert_eq!(owner.drops.items[0].entity.age, ITEM_LIFETIME - 1);
        owner.tick(&server).unwrap();
        assert!(owner.drops.is_empty());
        owner.tick(&server).unwrap();
        owner.finish(&server).unwrap();
        assert!(store.load_drops(SEED).unwrap().0.is_empty());
        let reopened = World::open(SEED, store.clone()).unwrap();
        assert!(Drops::load(&reopened).unwrap().is_empty());
        assert_eq!(store.saved_chunks().unwrap(), [(-1, 0)]);
    }
}

#[test]
fn one_full_world_snapshot_fits_the_bounded_codec_in_insertion_order() {
    for v in VERSIONS {
        let mut drops = Drops::default();
        for n in 0..DROP_LIMIT {
            let mut drop = item_for(v, "bread", (n % 64) as i32 + 1);
            drop.entity.position.x = n as f64 * 1.1 - 500.;
            drops.add(drop);
        }
        let snapshot = drops.snapshot(false).unwrap();
        let bytes = snapshot.encode(v, SEED).unwrap();
        let after = DropSnapshot::decode(&bytes, v, SEED).unwrap();
        assert_eq!(after.0.len(), DROP_LIMIT);
        for (item, saved) in drops.items.iter().zip(&after.0) {
            assert_eq!(item.uuid, saved.uuid);
            assert_eq!(item.stack, saved.stack);
            assert_eq!(item.entity.position, saved.position);
        }
    }
}

mod rejection;
