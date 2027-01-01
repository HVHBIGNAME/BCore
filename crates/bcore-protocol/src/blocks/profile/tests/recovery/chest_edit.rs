//! One player takes the left stack onto the cursor. A second player mines
//! the right half, then collects its drops and rebuilds it after a restart.
use super::*;
use crate::blocks::packets::{BlockHit, Click, ClickKind};
use bcore_registry::block_state;

const CUTS: [&str; 8] = [
    "staging",
    "prepared",
    "committed",
    "moved-1",
    "moved-2",
    "moved-3",
    "moved-0",
    "retired",
];

fn ready(player: &PlayerHandle, pos: [f64; 3]) {
    let mut ctx = player.context();
    ctx.position = pos;
    ctx.rotation = [0.; 2];
    ctx.player_loaded = true;
    ctx.pending_teleport = None;
    player.publish_context(ctx);
    player.publish_delivery(0, &[(0, 0), (1, 0)].into());
}

fn open(store: ChunkStore, who: usize) -> (ServerState, BlockOwner, PlayerHandle) {
    let world = World::open(SEED, store).unwrap();
    for x in [0, 1] {
        world.try_chunk_payload(x, 0).unwrap();
    }
    let server = ServerState::with_world(world);
    let mut owner = BlockOwner::new(&server).unwrap();
    let player = Login::reserve(&server, NAMES[who])
        .unwrap()
        .register([1; 16], &PlayerView::new(14.5, 65., 7.5));
    ready(&player, [14.5, 65., 7.5]);
    owner
        .inventories
        .insert(player.id, player.first_inventory.as_ref().unwrap().adopt());
    (server, owner, player)
}

fn hit(pos: BlockPos) -> BlockHit {
    BlockHit {
        pos,
        face: 1,
        offsets: [0.5, 1., 0.5],
        inside: false,
        world_border: false,
    }
}

pub(super) fn mine(store: ChunkStore, live: bool) {
    let (server, mut owner, viewer) = open(store, 1);
    let world = server.world();
    let plain = |id, n| plain_for(world.version(), id, n);
    let miner = server.join(NAMES[0], [2; 16]);
    ready(&miner, [14.5, 65., 7.5]);
    let [left, right] = positions();
    {
        let mut batch = world.try_updates(&owner.owner).unwrap().unwrap();
        let mut ctx = viewer.context();
        assert!(owner
            .open_chest(&server, &mut batch, &viewer, &mut ctx, hit(left))
            .unwrap());
        owner
            .click_chest(
                &server,
                &mut batch,
                &viewer,
                &mut ctx,
                Click {
                    window: 1,
                    state: 1,
                    slot: 27,
                    button: 0,
                    kind: ClickKind::Pickup,
                },
            )
            .unwrap();
        assert_eq!(
            owner.inventories[&viewer.id].cursor(),
            plain(item::BREAD, 3).as_ref()
        );
        let mut ctx = miner.context();
        owner
            .mine(&server, &mut batch, &miner, &mut ctx, 0, right, 1)
            .unwrap();
        for _ in 0..75 {
            server.tick_clock();
        }
        owner
            .mine(&server, &mut batch, &miner, &mut ctx, 2, right, 1)
            .unwrap();
        assert_eq!(batch.loaded_block(right), Some(block_state::AIR));
        let inv = &owner.inventories[&viewer.id];
        assert!(inv.chest().is_none() && inv.cursor().is_none());
        assert_eq!(inv.get(7), plain(item::BREAD, 5).as_ref());
    }
    if live {
        owner.tick(&server).unwrap();
    }
    owner.finish(&server).unwrap();
}

pub(super) fn place(store: ChunkStore, live: bool) {
    let (server, mut owner, builder) = open(store, 0);
    let world = server.world();
    let plain = |id, n| plain_for(world.version(), id, n);
    let right = positions()[1];
    ready(&builder, [16.5, 65., 4.5]);
    for _ in 0..10 {
        owner
            .drops
            .tick(&server, &world.blocks(), &mut owner.inventories);
    }
    assert!(owner.drops.is_empty());
    let inv = &owner.inventories[&builder.id];
    assert_eq!(inv.get(7), plain(item::BREAD, 8).as_ref());
    assert_eq!(inv.get(0), plain(item::CHEST, 1).as_ref());
    ready(&builder, [14.5, 65., 7.5]);
    {
        let mut batch = world.try_updates(&owner.owner).unwrap().unwrap();
        owner
            .place_block(
                &server,
                &mut batch,
                &builder,
                &builder.context(),
                0,
                hit(right - BlockPos::new(0, 1, 0)),
            )
            .unwrap();
        assert_eq!(
            batch.chest_layout(right, |_| false).unwrap().slot_count(),
            54
        );
        assert!(owner.inventories[&builder.id].get(0).is_none());
    }
    if live {
        owner.tick(&server).unwrap();
    }
    owner.finish(&server).unwrap();
}

// Builder and Viewer bread, both halves' bread (-1 = absent), ground bread,
// ground chest. Validate every physical slot as well as the aggregate counts.
const PAIRED: [i32; 6] = [1, 2, 3, 7, 0, 0];
const BROKEN: [i32; 6] = [1, 5, 0, -1, 7, 1];
const REBUILT: [i32; 6] = [8, 5, 0, 0, 0, 0];

fn check(store: &ChunkStore, expected: [i32; 6]) {
    let plain = |id, n| plain_for(store.version(), id, n);
    for (i, name) in NAMES.into_iter().enumerate() {
        let snapshot = storage::read(store, SEED, Key::offline(name))
            .unwrap()
            .unwrap();
        let mut inv = Inventory::default();
        inv.set(7, plain(item::BREAD, expected[i] as u8));
        assert_eq!(snapshot.inventory, inv.detached());
    }
    for (i, p) in positions().into_iter().enumerate() {
        let col = store.load(p.chunk().x, 0).unwrap().unwrap();
        let x = p.local().0 as usize;
        assert!(col.pending_block_entities().is_empty() && col.block_entities().is_empty());
        let quantity = expected[i + 2];
        if quantity < 0 {
            assert_eq!(col.get(x, 65, 4), Some(block_state::AIR));
            assert!(col.feature_block_entities().is_empty());
            continue;
        }
        let side = if expected == BROKEN {
            "single"
        } else {
            ["left", "right"][i]
        };
        let id = StructureAssets::bundled()
            .blocks
            .with_property(block_state::CHEST, "type", side)
            .unwrap();
        assert_eq!(col.get(x, 65, 4), Some(id));
        assert_eq!(col.feature_block_entities().len(), 1);
        let tag = col.feature_block_entities()[&(x, 65, 4)]
            .full_nbt()
            .unwrap();
        let chest = ChestInventory::from_nbt(
            LootEngine::vanilla_for(store.version().worldgen()).unwrap(),
            &tag,
        )
        .unwrap();
        assert!(chest.loot_table().is_none());
        assert_eq!(
            chest.slots().iter().flatten().count(),
            usize::from(quantity > 0)
        );
        assert_eq!(chest.slots()[0], plain(item::BREAD, quantity as u8));
    }
    let path = store.root().join("bcore-items.dat");
    if expected == PAIRED {
        assert!(!path.exists());
        return;
    }
    let raw = file::read(fs::File::open(path).unwrap()).unwrap();
    let entities = compound_list(raw.get("Entities").unwrap()).unwrap();
    let stacks: Vec<_> = entities
        .iter()
        .map(|e| crate::blocks::stack::read_stack(store.version(), e.get("Item").unwrap()).unwrap())
        .collect();
    let ground: Vec<_> = [
        plain(item::BREAD, expected[4] as u8),
        plain(item::CHEST, expected[5] as u8),
    ]
    .into_iter()
    .flatten()
    .collect();
    assert_eq!(stacks, ground);
}

#[test]
fn interrupted_split_and_replacement_never_duplicate_a_chest_its_drops_or_the_cursor() {
    for v in [OLD, NEW] {
        for rebuild in [false, true] {
            for (i, cut) in CUTS.into_iter().enumerate() {
                let dir = Scratch::new();
                let store = ChunkStore::at_version(&dir.0, v);
                initial(&store);
                transfer(store.clone(), false, 0);
                let (before, after, actions) = if rebuild {
                    mine(store.clone(), false);
                    (BROKEN, REBUILT, ["place", "place-stop"])
                } else {
                    (PAIRED, BROKEN, ["break", "break-stop"])
                };
                check(&store, before);
                crash(&store, cut, actions[i % 2]);
                if i <= 2 {
                    check(&store, before);
                }
                if cut == "committed" {
                    for point in &CUTS[3..] {
                        crash(&store, point, "recover");
                    }
                }
                for _ in 0..2 {
                    World::open(SEED, store.clone()).unwrap();
                    check(&store, if i < 2 { before } else { after });
                    assert!(!dir.0.join(".bcore-save-v1.staging").exists());
                    assert!(!dir.0.join(".bcore-save-v1.pending").exists());
                }
            }
        }
    }
}
