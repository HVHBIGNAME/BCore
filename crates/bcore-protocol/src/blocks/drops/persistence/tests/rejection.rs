//! Admission and capacity checks through the live gameplay queue.
use super::*;
use crate::blocks::packets::{BlockHit, BlockPacket};
use crate::gameplay::GameMode;
use crate::shared::PlayerHandle;
use bcore_core::BlockPos;
use bcore_registry::block_state;
use bcore_worldgen::block_entity::{ChestInventory, ChestKind, ChestSlots, PendingBlockEntity};
use bcore_worldgen::loot::LootEngine;
use bcore_worldgen::structure::template_pool::StructureAssets;

const LEFT: BlockPos = BlockPos::new(15, 65, 4);
const RIGHT: BlockPos = BlockPos::new(16, 65, 4);

fn seed_column(store: &ChunkStore, pos: BlockPos, side: &str, count: i32) -> u32 {
    let mut col = ChunkColumn::flat();
    let x = pos.local().0 as usize;
    for x in 0..16 {
        for z in 0..16 {
            assert!(col.set(x, 64, z, block_state::STONE));
        }
    }
    let state = StructureAssets::bundled()
        .blocks
        .with_property(block_state::TRAPPED_CHEST, "type", side)
        .unwrap();
    assert!(col.set(x, 65, 4, state));
    let kind = ChestKind::Trapped;
    let mut tag = Nbt::Compound(Fields::from([
        ("id".into(), Nbt::String(kind.id().into())),
        ("x".into(), Nbt::Int(pos.x)),
        ("y".into(), Nbt::Int(pos.y)),
        ("z".into(), Nbt::Int(pos.z)),
    ]));
    let engine = LootEngine::vanilla_for(store.version().worldgen()).unwrap();
    let mut slots = ChestSlots::default();
    slots[12] = Some(engine.item_stack("minecraft:bread", count).unwrap());
    ChestInventory::with_slots(engine, slots, None, 0)
        .unwrap()
        .write_nbt_for(&mut tag, kind)
        .unwrap();
    assert!(col.set_pending_block_entity(
        pos.chunk(),
        x,
        65,
        4,
        PendingBlockEntity::from_nbt(&tag)
    ));
    assert!(col
        .materialize_block_entity_for(store.version(), pos.chunk(), x, 65, 4)
        .unwrap());
    store.save(pos.chunk().x, 0, &col).unwrap();
    state
}

fn send(owner: &mut BlockOwner, server: &ServerState, player: &PlayerHandle, packet: BlockPacket) {
    let reply = server.blocks.submit(server, player, packet).unwrap();
    owner.tick(server).unwrap();
    reply.try_recv().unwrap().unwrap();
}

#[test]
fn creative_drop_budget_is_per_connection_and_decays_only_with_game_ticks() {
    for v in VERSIONS {
        let dir = Scratch::new(v);
        dir.0.save(0, 0, &ChunkColumn::flat()).unwrap();
        let world = World::open(SEED, dir.0.clone()).unwrap();
        world.try_chunk_payload(0, 0).unwrap();
        let server = ServerState::with_world(world);
        let mut owner = BlockOwner::new(&server).unwrap();
        let a = server.join("Builder", [1; 16]);
        let b = server.join("Viewer", [2; 16]);
        let stack = |v, count| BlockPacket::CreativeDrop(Some(item_for(v, "bread", count).stack));
        for player in [&a, &b] {
            let mut ctx = player.context();
            ctx.game_mode = GameMode::Creative;
            ctx.position = [5.5, 65., 5.5];
            player.publish_context(ctx);
            send(&mut owner, &server, player, stack(v, 64));
            let mut ctx = player.context();
            ctx.player_loaded = true;
            player.publish_context(ctx);
            send(&mut owner, &server, player, stack(v, 64));
            player.publish_delivery(0, &[(0, 0)].into());
            let foreign = VERSIONS.into_iter().find(|&other| other != v).unwrap();
            send(&mut owner, &server, player, stack(foreign, 1));
            send(&mut owner, &server, player, stack(v, 65));
            assert_eq!(player.context().creative_drops, Default::default());
            assert!(player.context().drop_random.is_none() && owner.drops.is_empty());
        }
        for _ in 0..74 {
            send(&mut owner, &server, &a, BlockPacket::CreativeDrop(None));
        }
        server.set_day_time(24_000);
        send(&mut owner, &server, &a, stack(v, 64));
        assert!(a.context().drop_random.is_none() && owner.drops.is_empty());
        send(&mut owner, &server, &b, stack(v, 64));
        assert_eq!(owner.drops.items.len(), 1);
        server.tick_clock();
        send(&mut owner, &server, &a, stack(v, 64));
        let checkpoint = a.context().drop_random.unwrap().state();
        assert_eq!(owner.drops.items.len(), 2);
        for _ in 0..19 {
            server.tick_clock();
        }
        send(&mut owner, &server, &a, stack(v, 64));
        assert_eq!(a.context().drop_random.unwrap().state(), checkpoint);
        assert_eq!(owner.drops.items.len(), 2);
        server.tick_clock();
        send(&mut owner, &server, &a, stack(v, 64));
        assert_ne!(a.context().drop_random.unwrap().state(), checkpoint);
        assert_eq!(owner.drops.items.len(), 3);
        owner.finish(&server).unwrap();
    }
}

#[test]
fn creative_drop_at_capacity_leaves_the_budget_and_rng_untouched() {
    for v in VERSIONS {
        let dir = Scratch::new(v);
        dir.0.save(0, 0, &ChunkColumn::flat()).unwrap();
        let mut dormant = Drops::default();
        for _ in 0..DROP_LIMIT {
            dormant.add(item_for(v, "dirt", 1));
        }
        save(&dir.0, &dormant);
        let world = World::open(SEED, dir.0.clone()).unwrap();
        world.try_chunk_payload(0, 0).unwrap();
        let server = ServerState::with_world(world);
        let mut owner = BlockOwner::new(&server).unwrap();
        let player = server.join("Builder", [1; 16]);
        let mut ctx = player.context();
        ctx.position = [5.5, 65., 5.5];
        ctx.game_mode = GameMode::Creative;
        ctx.player_loaded = true;
        player.publish_context(ctx);
        player.publish_delivery(0, &[(0, 0)].into());
        let stack = item_for(v, "bread", 1).stack;
        send(
            &mut owner,
            &server,
            &player,
            BlockPacket::CreativeDrop(Some(stack)),
        );
        assert_eq!(player.context().creative_drops, Default::default());
        assert!(player.context().drop_random.is_none());
        assert_eq!(owner.drops.items.len(), DROP_LIMIT);
        assert!(owner.drops.snapshot(true).is_none());
        owner.finish(&server).unwrap();
    }
}

#[test]
fn full_drop_list_keeps_the_powered_window_both_saved_columns_and_rng_unchanged() {
    for v in VERSIONS {
        let dir = Scratch::new(v);
        let store = &dir.0;
        let ids = [
            seed_column(store, LEFT, "left", 64),
            seed_column(store, RIGHT, "right", 13),
        ];
        let mut dormant = Drops::default();
        for _ in 0..DROP_LIMIT {
            dormant.add(item_for(v, "dirt", 1));
        }
        save(store, &dormant);
        let read = || {
            [
                store.chunk_path(0, 0),
                store.chunk_path(1, 0),
                store.root().join("bcore-items.dat"),
            ]
            .map(|p| fs::read(p).unwrap())
        };
        let original = read();
        let world = World::open(SEED, store.clone()).unwrap();
        let server = ServerState::with_world(world.clone());
        let mut owner = BlockOwner::new(&server).unwrap();
        let payloads = [0, 1].map(|x| world.try_chunk_payload(x, 0).unwrap());
        let miner = server.join("Builder", [1; 16]);
        let viewer = server.join("Viewer", [2; 16]);
        for player in [&miner, &viewer] {
            let mut ctx = player.context();
            ctx.position = [12.5, 65., 4.5];
            ctx.player_loaded = true;
            player.publish_context(ctx);
            player.publish_delivery(0, &[(0, 0), (1, 0)].into());
        }
        send(
            &mut owner,
            &server,
            &viewer,
            BlockPacket::Place {
                hand: 0,
                hit: BlockHit {
                    pos: RIGHT,
                    face: 2,
                    offsets: [0.5; 3],
                    inside: false,
                    world_border: false,
                },
                sequence: 1,
            },
        );
        let inventories = owner.inventories.clone();
        let menu = inventories[&viewer.id].chest().unwrap();
        for (i, n) in [(12, 13), (39, 64)] {
            assert_eq!(menu.slots[i].as_ref().unwrap().count(), n);
        }
        let sources = owner.drops.scatter.states();
        let seeds = [owner.sound_random.state(), owner.sound_seeds.state()];
        let mine = |action, sequence| BlockPacket::Action {
            action,
            pos: LEFT,
            face: 1,
            sequence,
        };
        send(&mut owner, &server, &miner, mine(0, 1));
        assert!(owner.mining.contains_key(&miner.id));
        for _ in 0..75 {
            server.tick_clock();
        }
        viewer.outbox.drain();
        send(&mut owner, &server, &miner, mine(2, 2));
        assert!(!owner.mining.contains_key(&miner.id));
        assert_eq!(owner.inventories, inventories);
        assert_eq!(owner.drops.items.len(), DROP_LIMIT);
        assert_eq!(owner.drops.scatter.states(), sources);
        assert_eq!(
            [owner.sound_random.state(), owner.sound_seeds.state()],
            seeds
        );
        assert!(owner.drops.snapshot(true).is_none() && !world.has_dirty_chunks());
        assert!(world.generation_progress(-1, 0).unwrap().is_none());
        for (i, p) in [LEFT, RIGHT].into_iter().enumerate() {
            assert_eq!(server.trapped_chest_signal(p), 1);
            assert_eq!(world.blocks().loaded_block(p), Some(ids[i]));
            assert_eq!(
                world.cached_payload(p.chunk().x, 0).as_ref(),
                Some(&payloads[i])
            );
        }
        owner.finish(&server).unwrap();
        assert!(read() == original);
    }
}
