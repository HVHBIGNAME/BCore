//! The player is in pickup range throughout. On the tick the delay reaches zero,
//! another fire contact kills the stack, while an extinguished stack is collected.
use super::*;
use crate::blocks::DropSnapshot;
use crate::entity::{CB_REMOVE_ENTITIES, CB_SPAWN_ENTITY, CB_TAKE_ITEM};
use crate::packet::{read_frame, read_varint};
use bcore_worldgen::block_predicate::catalog;

const CUTS: [&str; 6] = [
    "staging",
    "prepared",
    "committed",
    "moved-1",
    "moved-0",
    "retired",
];
const NEAR: [f64; 3] = [7.5, 65., 2.5];

fn inventory(version: ChunkStoreVersion, count: u8) -> Inventory {
    let mut inv = Inventory::default();
    inv.set(7, plain_for(version, item::BREAD, count));
    inv.detached()
}

fn seed(store: &ChunkStore, block: &str, entity: &Nbt) {
    store.prepare_world(SEED).unwrap();
    let mut column = ChunkColumn::flat();
    for x in [7, 8] {
        assert!(column.set(x, 64, 2, bcore_registry::block_state::STONE));
    }
    assert!(column.set(8, 65, 2, catalog().default_state(block).unwrap()));
    store.save(0, 0, &column).unwrap();
    let v = store.version();
    let list = Nbt::List {
        element_type: 10,
        values: vec![entity.clone()],
    };
    let root = Nbt::Compound(Fields::from([
        ("DataVersion".into(), Nbt::Int(v.data_version())),
        ("bcore".into(), Nbt::Compound(identity(v, SEED))),
        ("Entities".into(), list),
    ]));
    let drops = DropSnapshot::decode(&file::encode(&root).unwrap(), v, SEED).unwrap();
    let builder = Snapshot {
        inventory: inventory(v, 10),
        ..Default::default()
    };
    let key = Key::offline(NAMES[0]);
    SaveProfiles(BTreeMap::from([(key, Arc::new(builder))]))
        .write_with(Some(store), SEED, |save| {
            save.drops(&drops).map_err(Into::into)
        })
        .unwrap();
}

fn events(mut bytes: &[u8], id: &mut Option<i32>) -> (usize, usize) {
    let mut takes = 0;
    let mut removes = 0;
    while !bytes.is_empty() {
        let (packet, body) = read_frame(&mut bytes).unwrap();
        let mut data = body.as_slice();
        match packet {
            CB_SPAWN_ENTITY => assert!(id.replace(read_varint(&mut data).unwrap()).is_none()),
            CB_TAKE_ITEM => {
                assert_eq!(Some(read_varint(&mut data).unwrap()), *id);
                assert_eq!(
                    read_varint(&mut data).unwrap(),
                    crate::join::PLAY_LOGIN_ENTITY_ID
                );
                assert_eq!(read_varint(&mut data).unwrap(), 3);
                takes += 1;
            }
            CB_REMOVE_ENTITIES => {
                assert_eq!(read_varint(&mut data).unwrap(), 1);
                assert_eq!(Some(read_varint(&mut data).unwrap()), *id);
                removes += 1;
            }
            _ => {}
        }
    }
    assert!(id.is_some());
    (takes, removes)
}

pub(super) fn advance(store: ChunkStore, live: bool, ticks: usize) {
    let world = World::open(SEED, store).unwrap();
    world.try_chunk_payload(0, 0).unwrap();
    let server = ServerState::with_world(world.clone());
    let mut owner = BlockOwner::new(&server).unwrap();
    let [x, y, z] = NEAR;
    let player = Login::reserve(&server, NAMES[0])
        .unwrap()
        .register([7; 16], &PlayerView::new(x, y, z));
    let mut ctx = player.context();
    ctx.player_loaded = true;
    ctx.pending_teleport = None;
    player.publish_context(ctx);
    player.publish_delivery(0, &[(0, 0)].into());
    owner
        .inventories
        .insert(player.id, player.first_inventory.as_ref().unwrap().adopt());
    let block = world
        .blocks()
        .loaded_block(BlockPos::new(8, 65, 2))
        .unwrap();
    let rescued = block == catalog().default_state("water").unwrap();
    let mut id = None;
    for tick in 0..ticks {
        owner
            .drops
            .tick(&server, &world.blocks(), &mut owner.inventories);
        let taken = tick == 1 && rescued;
        assert_eq!(
            events(&player.outbox.drain(), &mut id),
            (usize::from(taken), tick)
        );
        assert_eq!(owner.drops.is_empty(), tick == 1);
        if taken {
            assert_eq!(
                owner.inventories[&player.id].detached(),
                inventory(world.version(), 13)
            );
        } else {
            assert_eq!(
                owner.inventories[&player.id],
                inventory(world.version(), 10)
            );
        }
    }
    assert!(owner.drops.snapshot(false).is_some());
    // An independent profile change makes a split install observable even
    // when the stack burns up and all of the player's slots stay unchanged.
    server.leave(player.id);
    if live {
        owner.tick(&server).unwrap();
    }
    owner.finish(&server).unwrap();
}

fn check(store: &ChunkStore, item: Option<&Nbt>, near: bool, count: u8) {
    let saved = storage::read(store, SEED, Key::offline(NAMES[0]))
        .unwrap()
        .unwrap();
    assert_eq!(saved.context.position, if near { NEAR } else { [0.; 3] });
    assert_eq!(saved.inventory, inventory(store.version(), count));
    let file = fs::File::open(store.root().join("bcore-items.dat")).unwrap();
    let tag = file::read(file).unwrap();
    let entities = compound_list(tag.get("Entities").unwrap()).unwrap();
    assert_eq!(entities.len(), usize::from(item.is_some()));
    assert_eq!(entities.first(), item);
}

#[test]
fn interrupted_ignition_destruction_and_rescue_keep_one_item_revision() {
    let capture: Value =
        serde_json::from_slice(include_bytes!("../../../../../data/item_damage_26_3.json"))
            .unwrap();
    let mut lit = native_fields(&capture["rules"]["saves"][1]);
    let after_ignition = Nbt::Compound(lit.clone());
    let mut fresh = lit.clone();
    fresh.extend([
        ("Age".into(), Nbt::Short(7)),
        ("Health".into(), Nbt::Short(5)),
        ("Fire".into(), Nbt::Short(0)),
        ("PickupDelay".into(), Nbt::Short(10)),
        ("Pos".into(), doubles([8.5, 65.25, 2.5])),
        ("Motion".into(), doubles([0.; 3])),
        ("fall_distance".into(), Nbt::Double(0.)),
    ]);
    lit.insert("PickupDelay".into(), Nbt::Short(2));
    let fresh = Nbt::Compound(fresh);
    let lit = Nbt::Compound(lit);
    for version in [OLD, NEW] {
        for (block, before, after, count) in [
            ("fire", &fresh, Some(&after_ignition), 10),
            ("fire", &lit, None, 10),
            ("water", &lit, None, 13),
        ] {
            let actions = if after.is_some() {
                ["contact", "contact-stop"]
            } else {
                ["collect", "collect-stop"]
            };
            for (i, cut) in CUTS.into_iter().enumerate() {
                let dir = Scratch::new();
                let store = ChunkStore::at_version(&dir.0, version);
                seed(&store, block, before);
                let column = fs::read(store.chunk_path(0, 0)).unwrap();
                crash(&store, cut, actions[i % 2]);
                if i <= 2 {
                    check(&store, Some(before), false, 10);
                } else if cut == "moved-1" {
                    check(&store, after, false, 10);
                }
                if cut == "committed" {
                    for point in &CUTS[3..] {
                        crash(&store, point, "recover");
                    }
                }
                for _ in 0..2 {
                    World::open(SEED, store.clone()).unwrap();
                    if i < 2 {
                        check(&store, Some(before), false, 10);
                    } else {
                        check(&store, after, true, count);
                    }
                    assert!(fs::read(store.chunk_path(0, 0)).unwrap() == column);
                    assert!(!dir.0.join(".bcore-save-v1.staging").exists());
                    assert!(!dir.0.join(".bcore-save-v1.pending").exists());
                }
            }
        }
    }
}
