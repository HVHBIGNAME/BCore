//! Abrupt process exits while splitting a stack between two players, the two
//! halves of one chest and a dropped item. Each child uses the real writer.
use super::*;
use crate::chunk::ChunkColumn;
use crate::game_rules::{tests::set, Rule};
use crate::gameplay::{Difficulty, WorldClock};
use bcore_core::BlockPos;
use bcore_worldgen::block_entity::{ChestInventory, PendingBlockEntity};
use bcore_worldgen::structure::template_pool::StructureAssets;
use std::process::Command;

mod chest_edit;
mod creative;
mod item_damage;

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
    initial_with_item(store, item::BREAD);
}

fn initial_with_item(store: &ChunkStore, id: u32) {
    store.prepare_world(SEED).unwrap();
    let registry = &StructureAssets::bundled().blocks;
    for (pos, side) in positions().into_iter().zip(["left", "right"]) {
        let mut column = ChunkColumn::flat();
        for z in 0..16 {
            assert!(column.set(15, 64, z, bcore_registry::block_state::STONE));
            assert!(column.set(14, 64, z, bcore_registry::block_state::STONE));
            if pos == positions()[1] {
                assert!(column.set(0, 64, z, bcore_registry::block_state::STONE));
                assert!(column.set(1, 64, z, bcore_registry::block_state::STONE));
            }
        }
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
            .materialize_block_entity_for(store.version(), pos.chunk(), x, 65, 4)
            .unwrap());
        store.save(pos.chunk().x, 0, &column).unwrap();
    }
    let mut builder = Snapshot::default();
    builder.inventory.set(7, plain_for(store.version(), id, 13));
    let key = Key::offline(NAMES[0]);
    SaveProfiles(BTreeMap::from([(key, Arc::new(builder))]))
        .write_with(Some(store), SEED, |_| Ok(()))
        .unwrap();
    assert_eq!(counts_for(store, id), BEFORE);
}

fn counts(store: &ChunkStore) -> [i32; 4] {
    counts_for(store, item::BREAD)
}

fn counts_for(store: &ChunkStore, id: u32) -> [i32; 4] {
    let plain = |n| plain_for(store.version(), id, n);
    let [a, b] = NAMES.map(|name| {
        let Some(s) = storage::read(store, SEED, Key::offline(name)).unwrap() else {
            return 0;
        };
        let n = s.inventory.get(7).map_or(0, |item| item.count());
        let mut expected = Inventory::default();
        expected.set(7, plain(n as u8));
        assert_eq!(s.inventory, expected.detached());
        n
    });
    let [left, right] = positions().map(|pos| {
        let column = store.load(pos.chunk().x, 0).unwrap().unwrap();
        let be = &column.feature_block_entities()[&(pos.local().0 as usize, 65, 4)];
        let chest = ChestInventory::from_nbt(
            LootEngine::vanilla_for(store.version().worldgen()).unwrap(),
            &be.full_nbt().unwrap(),
        )
        .unwrap();
        assert!(chest.slots()[1..].iter().all(Option::is_none));
        let n = chest.slots()[0].as_ref().map_or(0, |s| s.count());
        assert_eq!(chest.slots()[0], plain(n as u8));
        n
    });
    [a, b, left, right]
}

fn transfer(store: ChunkStore, live: bool, thrown: u8) {
    let world = World::open(SEED, store).unwrap();
    for x in [0, 1] {
        world.try_chunk(x, 0).unwrap();
    }
    let server = ServerState::with_world(world.clone());
    let mut owner = BlockOwner::new(&server).unwrap();
    let mut source = None;
    for (n, name) in NAMES.into_iter().enumerate() {
        let player = Login::reserve(&server, name)
            .unwrap()
            .register([n as u8; 16], &PlayerView::new(15., 65., 4.));
        let mut inv = player.first_inventory.as_ref().unwrap().adopt();
        assert_eq!(inv.get(7).map_or(0, |s| s.count()), BEFORE[n]);
        let item = source.get_or_insert_with(|| inv.get(7).unwrap().clone());
        inv.set(7, Some(item.with_count(AFTER[n])));
        owner.inventories.insert(player.id, inv);
        if n == 0 && thrown > 0 {
            let mut ctx = player.context();
            owner
                .drops
                .throw(&player, &mut ctx, item.with_count(thrown.into()));
            player.publish_context(ctx);
        }
    }
    {
        let mut batch = world.try_updates(&owner.owner).unwrap().unwrap();
        let layout = batch.chest_layout(positions()[0], |_| false).unwrap();
        let old = batch.open_chest(layout, false, |_| true).unwrap().unwrap();
        assert_eq!(old.len(), 54);
        assert!(old.iter().all(Option::is_none));
        let mut slots = old.to_vec();
        let item = source.unwrap();
        slots[27] = Some(item.with_count(AFTER[2]));
        slots[0] = Some(item.with_count(AFTER[3] - i32::from(thrown)));
        assert!(batch.replace_chest_slots(layout, &old, &slots).unwrap());
    }
    if thrown > 0 {
        set(&server, Rule::AdvanceTime, false);
        server.set_difficulty(Difficulty::Hard);
        server.set_day_time(18000);
        server.tick_clock();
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
            "live" => transfer(store, true, 0),
            "stop" => transfer(store, false, 0),
            "throw" => transfer(store, true, 4),
            "throw-stop" => transfer(store, false, 4),
            "creative" => creative::throw(store),
            "pickup" => pickup(store, true),
            "pickup-stop" => pickup(store, false),
            "break" => chest_edit::mine(store, true),
            "break-stop" => chest_edit::mine(store, false),
            "place" => chest_edit::place(store, true),
            "place-stop" => chest_edit::place(store, false),
            "contact" => item_damage::advance(store, true, 1),
            "contact-stop" => item_damage::advance(store, false, 1),
            "collect" => item_damage::advance(store, true, 2),
            "collect-stop" => item_damage::advance(store, false, 2),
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

fn pickup(store: ChunkStore, live: bool) {
    let world = World::open(SEED, store).unwrap();
    world.try_chunk_payload(0, 0).unwrap();
    let server = ServerState::with_world(world.clone());
    let mut owner = BlockOwner::new(&server).unwrap();
    let player = Login::reserve(&server, NAMES[0])
        .unwrap()
        .register([9; 16], &PlayerView::new(15., 65., 7.));
    let mut ctx = player.context();
    ctx.pending_teleport = None;
    ctx.player_loaded = true;
    player.publish_context(ctx);
    player.publish_delivery(0, &[(0, 0)].into());
    // Pickup must adopt the saved inventory and merge into the original slot.
    let expected = player
        .first_inventory
        .as_ref()
        .unwrap()
        .inventory
        .get(7)
        .unwrap()
        .with_count(5);
    for _ in 0..70 {
        owner
            .drops
            .tick(&server, &world.blocks(), &mut owner.inventories);
        if owner.drops.is_empty() {
            break;
        }
    }
    assert!(owner.drops.is_empty());
    assert_eq!(owner.inventories[&player.id].get(7), Some(&expected));
    set(&server, Rule::AdvanceTime, true);
    server.set_difficulty(Difficulty::Normal);
    server.tick_clock();
    if live {
        owner.tick(&server).unwrap();
    }
    owner.finish(&server).unwrap();
}

fn all_counts(store: &ChunkStore, id: u32) -> [i32; 5] {
    let [a, b, l, r] = counts_for(store, id);
    let path = store.root().join("bcore-items.dat");
    let mut total = 0;
    if path.exists() {
        let raw = file::read(fs::File::open(path).unwrap()).unwrap();
        let items = compound_list(raw.get("Entities").unwrap()).unwrap();
        assert!(items.len() <= 1);
        for item in items {
            assert_eq!(
                item.get("Thrower"),
                Some(&uuid_tag(Key::offline(NAMES[0]).0))
            );
            let stack =
                crate::blocks::stack::read_stack(store.version(), item.get("Item").unwrap())
                    .unwrap();
            assert_eq!(stack.gameplay_id(), id);
            total += stack.count();
        }
    }
    [a, b, l, r, total]
}

const THROWN: [i32; 5] = [1, 2, 3, 3, 4];
const COLLECTED: [i32; 5] = [5, 2, 3, 3, 0];

fn check_settings(server: &ServerState, counts: [i32; 5]) {
    let (advance, difficulty, clock) = match counts {
        THROWN => (
            false,
            Difficulty::Hard,
            WorldClock {
                game_time: 1,
                overworld_time: 18000,
                end_time: 0,
            },
        ),
        COLLECTED => (
            true,
            Difficulty::Normal,
            WorldClock {
                game_time: 2,
                overworld_time: 18001,
                end_time: 1,
            },
        ),
        _ => (true, Difficulty::default(), WorldClock::default()),
    };
    assert_eq!(server.rule(Rule::AdvanceTime), advance);
    assert_eq!(server.difficulty(), difficulty);
    assert_eq!(server.clock_snapshot(), clock);
}

fn first_throw_checkpoint() -> u64 {
    use bcore_worldgen::loot::{LegacyRandom, LootRng};
    let mut rng = LegacyRandom::new(-1391867440735952669);
    for _ in 0..4 {
        rng.next_float();
    }
    rng.state()
}

#[test]
fn interrupted_throw_and_pickup_are_recovered_exactly_once() {
    for version in [OLD, NEW] {
        check_interrupted_transfer(version, item::BREAD);
    }
}

#[test]
fn catalog_777_item_recovers_across_profiles_both_chest_halves_and_drops() {
    let id = bcore_registry::gameplay_item_id("minecraft:blue_cushion").unwrap();
    assert!(bcore_registry::registry_key("ITEM", id).is_none());
    check_interrupted_transfer(NEW, id);
}

fn check_interrupted_transfer(v: ChunkStoreVersion, id: u32) {
    let throw_cuts = [
        "staging",
        "prepared",
        "committed",
        "moved-2",
        "moved-3",
        "moved-4",
        "moved-0",
        "moved-1",
        "moved-5",
        "retired",
    ];
    let take_cuts = [
        "staging",
        "prepared",
        "committed",
        "moved-1",
        "moved-0",
        "moved-2",
        "retired",
    ];
    let all_counts = |store: &ChunkStore| all_counts(store, id);
    for (take, cuts) in [(false, &throw_cuts[..]), (true, &take_cuts[..])] {
        for (n, point) in cuts.iter().enumerate() {
            let dir = Scratch::new();
            let store = ChunkStore::at_version(&dir.0, v);
            initial_with_item(&store, id);
            let (before, after, operations) = if take {
                transfer(store.clone(), false, 4);
                (THROWN, COLLECTED, ["pickup", "pickup-stop"])
            } else {
                ([13, 0, 0, 0, 0], THROWN, ["throw", "throw-stop"])
            };
            assert_eq!(all_counts(&store), before);
            let settings = dir.0.join("bcore-game-rules.dat");
            let previous = fs::read(&settings).ok();
            assert_eq!(previous.is_some(), take);
            crash(&store, point, operations[n % 2]);
            // Settings are installed last, after both profiles and the item file.
            if n < cuts.len() - 2 {
                assert_eq!(fs::read(&settings).ok(), previous);
            } else {
                assert_ne!(Some(fs::read(&settings).unwrap()), previous);
            }
            if n <= 2 {
                assert_eq!(all_counts(&store), before);
            }
            if *point == "moved-4" {
                assert_eq!(all_counts(&store), [13, 0, 3, 3, 4]);
            }
            if take && *point == "moved-1" {
                assert_eq!(all_counts(&store), [1, 2, 3, 3, 0]);
            }
            if *point == "committed" {
                for cut in &cuts[3..] {
                    crash(&store, cut, "recover");
                }
            }
            let expected_counts = if n < 2 { before } else { after };
            for _ in 0..2 {
                let server = ServerState::with_world(World::open(SEED, store.clone()).unwrap());
                let thrown = take || n >= 2;
                assert_eq!(settings.exists(), thrown);
                check_settings(&server, expected_counts);
                let saved = storage::read(&store, SEED, Key::offline(NAMES[0]))
                    .unwrap()
                    .unwrap();
                // The throw advances four native floats in the same revision as the
                // ground item. Collecting it must never consume another draw.
                let expected = thrown.then(first_throw_checkpoint);
                assert_eq!(
                    saved.context.drop_random.map(|rng| rng.state()),
                    expected,
                    "{v:?} {take} {point}"
                );
                assert_eq!(all_counts(&store), expected_counts, "{v:?} {take} {point}");
                assert_eq!(all_counts(&store).into_iter().sum::<i32>(), 13);
                assert!(!dir.0.join(".bcore-save-v1.pending").exists());
                assert!(!dir.0.join(".bcore-save-v1.staging").exists());
            }
        }
    }
}

#[test]
fn conflicting_or_damaged_settings_block_the_entire_throw_until_repaired() {
    for version in [OLD, NEW] {
        let dir = Scratch::new();
        let store = ChunkStore::at_version(&dir.0, version);
        initial(&store);
        crash(&store, "committed", "throw");
        let staged = dir.0.join(".bcore-save-v1.pending/5.new");
        let dest = dir.0.join("bcore-game-rules.dat");
        let original = fs::read(&staged).unwrap();
        let different = crate::game_rules::SettingsSnapshot::default()
            .encode(version, SEED)
            .unwrap();
        let blocked = || {
            assert!(World::open(SEED, store.clone()).is_err());
            assert_eq!(counts(&store), BEFORE);
            assert!(!dir.0.join("bcore-items.dat").exists());
        };
        fs::write(&dest, &different).unwrap();
        blocked();
        assert_eq!(fs::read(&dest).unwrap(), different);
        fs::remove_file(&dest).unwrap();
        fs::write(&staged, &original[..original.len() / 2]).unwrap();
        blocked();
        assert!(!dest.exists());
        fs::write(staged, original).unwrap();
        let server = ServerState::with_world(World::open(SEED, store.clone()).unwrap());
        assert_eq!(all_counts(&store, item::BREAD), THROWN);
        check_settings(&server, THROWN);
    }
}

#[test]
fn an_unrelated_item_revision_or_corrupt_stage_blocks_both_chests_and_players() {
    let dir = Scratch::new();
    let store = ChunkStore::at_26_3(&dir.0);
    initial(&store);
    crash(&store, "committed", "throw");
    let staged = dir.0.join(".bcore-save-v1.pending/4.new");
    let dest = dir.0.join("bcore-items.dat");
    let original = fs::read(&staged).unwrap();
    let different = crate::blocks::DropSnapshot::default()
        .encode(NEW, SEED)
        .unwrap();
    fs::write(&dest, &different).unwrap();
    assert!(World::open(SEED, store.clone()).is_err());
    assert_eq!(counts(&store), BEFORE);
    assert_eq!(fs::read(&dest).unwrap(), different);
    fs::remove_file(dest).unwrap();
    fs::write(&staged, &original[..original.len() / 2]).unwrap();
    assert!(World::open(SEED, store.clone()).is_err());
    assert_eq!(counts(&store), BEFORE);
    fs::write(staged, original).unwrap();
    World::open(SEED, store.clone()).unwrap();
    assert_eq!(all_counts(&store, item::BREAD), THROWN);
}
