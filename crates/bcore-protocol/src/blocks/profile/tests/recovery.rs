//! Abrupt process exits while splitting a stack between two players and the
//! two halves of one chest. Each child uses the actual live or shutdown writer.
use super::*;
use crate::chunk::ChunkColumn;
use bcore_core::BlockPos;
use bcore_worldgen::block_entity::{ChestInventory, PendingBlockEntity};
use bcore_worldgen::structure::template_pool::StructureAssets;
use std::process::Command;

const NAMES: [&str; 2] = ["Builder", "Viewer"];
const BEFORE: [i32; 4] = [13, 0, 0, 0];
const AFTER: [i32; 4] = [1, 2, 3, 7];
const CUTS: [&str; 8] = [
    "staging",
    "prepared",
    "committed",
    "moved-2",
    "moved-3",
    "moved-0",
    "moved-1",
    "retired",
];

fn positions() -> [BlockPos; 2] {
    [15, 16].map(|x| BlockPos::new(x, 65, 4))
}

fn initial(store: &ChunkStore) {
    store.prepare_world(SEED).unwrap();
    let registry = &StructureAssets::bundled().blocks;
    for (pos, side) in positions().into_iter().zip(["left", "right"]) {
        let mut column = ChunkColumn::flat();
        let state = registry
            .with_property(bcore_registry::block_state::CHEST, "type", side)
            .unwrap();
        let x = pos.local().0 as usize;
        assert!(column.set(x, 65, 4, state));
        assert!(column.set_pending_block_entity(
            pos.chunk(),
            x,
            65,
            4,
            PendingBlockEntity::dummy((pos.x, 65, 4))
        ));
        assert!(column
            .materialize_block_entity(pos.chunk(), x, 65, 4)
            .unwrap());
        store.save(pos.chunk().x, 0, &column).unwrap();
    }
    let mut builder = Snapshot::default();
    builder.inventory.set(7, plain(item::BREAD, 13));
    let key = Key::offline(NAMES[0]);
    SaveProfiles(BTreeMap::from([(key, Arc::new(builder))]))
        .write_with(Some(store), SEED, |_| Ok(()))
        .unwrap();
    assert_eq!(counts(store), BEFORE);
}

fn counts(store: &ChunkStore) -> [i32; 4] {
    let [a, b] = NAMES.map(|name| {
        storage::read(store, SEED, Key::offline(name))
            .unwrap()
            .and_then(|s| s.inventory.get(7).map(|item| item.count()))
            .unwrap_or(0)
    });
    let [left, right] = positions().map(|pos| {
        let column = store.load(pos.chunk().x, 0).unwrap().unwrap();
        let be = &column.feature_block_entities()[&(pos.local().0 as usize, 65, 4)];
        let chest =
            ChestInventory::from_nbt(LootEngine::vanilla().unwrap(), &be.full_nbt().unwrap())
                .unwrap();
        chest.slots().iter().flatten().map(|s| s.count()).sum()
    });
    [a, b, left, right]
}

fn transfer(store: ChunkStore, live: bool) {
    let world = World::open(SEED, store).unwrap();
    for x in [0, 1] {
        world.try_chunk(x, 0).unwrap();
    }
    let server = ServerState::with_world(world.clone());
    let mut owner = BlockOwner::new(&server).unwrap();
    for (n, name) in NAMES.into_iter().enumerate() {
        let player = Login::reserve(&server, name)
            .unwrap()
            .register([n as u8; 16], &PlayerView::new(15., 65., 4.));
        let mut inv = player.first_inventory.as_ref().unwrap().adopt();
        assert_eq!(inv.get(7).map_or(0, |s| s.count()), BEFORE[n]);
        inv.set(7, plain(item::BREAD, AFTER[n] as u8));
        owner.inventories.insert(player.id, inv);
    }
    {
        let mut batch = world.try_updates(&owner.owner).unwrap().unwrap();
        let layout = batch.chest_layout(positions()[0], |_| false).unwrap();
        let old = batch.open_chest(layout, false, |_| true).unwrap().unwrap();
        assert_eq!(old.len(), 54);
        assert!(old.iter().all(Option::is_none));
        let mut slots = old.to_vec();
        slots[27] = plain(item::BREAD, AFTER[2] as u8);
        slots[0] = plain(item::BREAD, AFTER[3] as u8);
        assert!(batch.replace_chest_slots(layout, &old, &slots).unwrap());
    }
    if live {
        owner.tick(&server).unwrap();
    }
    owner.finish(&server).unwrap();
}

fn crash(store: &ChunkStore, point: &str, operation: &str) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "blocks::profile::tests::recovery::process_exit_at_each_boundary_reopens_one_complete_revision", "--nocapture"])
        .env("BCORE_TEST_SAVE_ROOT", store.root())
        .env("BCORE_TEST_SAVE_VERSION", store.version().minecraft())
        .env("BCORE_TEST_SAVE_CUT", point)
        .env("BCORE_TEST_SAVE_ACTION", operation)
        .output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(86),
        "{point} {operation}: {output:?}"
    );
}

#[test]
fn process_exit_at_each_boundary_reopens_one_complete_revision() {
    if let Some(root) = std::env::var_os("BCORE_TEST_SAVE_ROOT") {
        let version = match std::env::var("BCORE_TEST_SAVE_VERSION").unwrap().as_str() {
            "26.2" => OLD,
            "26.3" => NEW,
            _ => unreachable!(),
        };
        let store = ChunkStore::at_version(root, version);
        match std::env::var("BCORE_TEST_SAVE_ACTION").unwrap().as_str() {
            "recover" => store.prepare_world(SEED).unwrap(),
            "live" => transfer(store, true),
            "stop" => transfer(store, false),
            _ => unreachable!(),
        }
        panic!("child did not reach the selected interruption point");
    }
    for v in [OLD, NEW] {
        for (n, point) in CUTS.into_iter().enumerate() {
            let dir = Scratch::new();
            let store = ChunkStore::at_version(&dir.0, v);
            initial(&store);
            crash(&store, point, if n % 2 == 0 { "live" } else { "stop" });
            let expected = if n < 2 { BEFORE } else { AFTER };
            match point {
                "staging" | "prepared" | "committed" => assert_eq!(counts(&store), BEFORE),
                "moved-2" => assert_eq!(counts(&store), [13, 0, 3, 0]),
                "moved-3" => assert_eq!(counts(&store), [13, 0, 3, 7]),
                "moved-0" => assert!(matches!(counts(&store), [1, 0, 3, 7] | [13, 2, 3, 7])),
                _ => assert_eq!(counts(&store), AFTER),
            }
            if point == "committed" {
                for cut in &CUTS[3..] {
                    crash(&store, cut, "recover");
                }
            }
            for _ in 0..2 {
                World::open(SEED, store.clone()).unwrap();
                assert_eq!(counts(&store), expected, "{v:?} {point}");
                assert!(!fs::read_dir(&dir.0).unwrap().any(|e| e
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".bcore-save")));
            }
        }
    }
}

#[test]
fn corrupt_or_conflicting_player_revision_preserves_every_other_file_on_restart() {
    let dir = Scratch::new();
    let store = ChunkStore::at_26_3(&dir.0);
    initial(&store);
    crash(&store, "committed", "live");
    let key = Key::offline(NAMES[0]);
    let player = key.path(&store, false).unwrap();
    let original = fs::read(&player).unwrap();
    let chunks = || [0, 1].map(|x| fs::read(store.chunk_path(x, 0)).unwrap());
    let before = chunks();
    for bytes in [
        b"corrupt".to_vec(),
        file::encode(&Snapshot::default().encode(NEW, SEED, key).unwrap()).unwrap(),
    ] {
        fs::write(&player, &bytes).unwrap();
        assert!(World::open(SEED, store.clone()).is_err());
        assert_eq!(fs::read(&player).unwrap(), bytes);
        assert_eq!(chunks(), before);
        assert!(!Key::offline(NAMES[1]).path(&store, false).unwrap().exists());
    }
    fs::write(player, original).unwrap();
    store.prepare_world(SEED).unwrap();
    assert_eq!(counts(&store), AFTER);
}
