//! Creating an item outside the creative menu leaves every player slot intact.
//! The profile checkpoint must still be in the same live save as the item.
use super::*;
use crate::blocks::packets::BlockPacket;

pub(super) fn throw(store: ChunkStore) {
    let world = World::open(SEED, store).unwrap();
    world.try_chunk_payload(0, 0).unwrap();
    let stack = plain_for(world.version(), item::BREAD, 64).unwrap();
    let server = ServerState::with_world(world);
    let mut owner = BlockOwner::new(&server).unwrap();
    let player = Login::reserve(&server, NAMES[0])
        .unwrap()
        .register([7; 16], &PlayerView::new(14.5, 65., 7.5));
    let mut ctx = player.context();
    ctx.game_mode = GameMode::Creative;
    ctx.player_loaded = true;
    ctx.pending_teleport = None;
    player.publish_context(ctx);
    player.publish_delivery(0, &[(0, 0)].into());
    let reply = server
        .blocks
        .submit(&server, &player, BlockPacket::CreativeDrop(Some(stack)))
        .unwrap();
    owner.tick(&server).unwrap();
    reply.try_recv().unwrap().unwrap();
    owner.finish(&server).unwrap();
}

#[test]
fn interrupted_creative_throw_saves_the_rng_even_when_no_slot_changed() {
    let cuts = [
        "staging",
        "prepared",
        "committed",
        "moved-1",
        "moved-0",
        "retired",
    ];
    for version in [OLD, NEW] {
        for (n, point) in cuts.into_iter().enumerate() {
            let dir = Scratch::new();
            let store = ChunkStore::at_version(&dir.0, version);
            initial(&store);
            crash(&store, point, "creative");
            if point == "committed" {
                for cut in &cuts[3..] {
                    crash(&store, cut, "recover");
                }
            }
            let committed = n >= 2;
            for _ in 0..2 {
                World::open(SEED, store.clone()).unwrap();
                assert_eq!(
                    all_counts(&store, item::BREAD),
                    [13, 0, 0, 0, if committed { 64 } else { 0 }]
                );
                let saved = storage::read(&store, SEED, Key::offline(NAMES[0]))
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    saved.context.drop_random.map(|r| r.state()),
                    committed.then(first_throw_checkpoint)
                );
                assert_eq!(saved.context.creative_drops, Default::default());
                assert!(!dir.0.join(".bcore-save-v1.pending").exists());
                assert!(!dir.0.join(".bcore-save-v1.staging").exists());
            }
        }
    }
}
