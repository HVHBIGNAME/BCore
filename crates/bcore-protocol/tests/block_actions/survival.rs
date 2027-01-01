//! Exercise both wire versions without translating received payloads in the client.
use std::io::Cursor;

use bcore_core::{varint::encode_varint, BlockPos};
use bcore_protocol::blocks::packets::{CB_BLOCK_DESTRUCTION, SB_CONTAINER_CLICK};
use bcore_protocol::chunk::block_state::{AIR, DIRT};
use bcore_protocol::packet::read_varint;
use bcore_protocol::protocol::{Packet as Wire, ProtocolVersion};

use super::client::{packed, Client, Packet};
use super::server::Fixture;

fn ids(values: &[i32]) -> Vec<u8> {
    let mut data = Vec::new();
    for &value in values {
        encode_varint(value, &mut data);
    }
    data
}

fn contains(packets: &[Packet], id: i32, bytes: &[u8]) -> bool {
    packets.iter().any(|p| p.id == id && p.body == bytes)
}

fn cracks(packets: &[Packet], pos: BlockPos, stage: u8) -> bool {
    packets.iter().any(|p| {
        p.id == CB_BLOCK_DESTRUCTION
            && p.body
                .ends_with(&[packed(pos).as_slice(), &[stage]].concat())
    })
}

fn spawn(packets: &[Packet], version: ProtocolVersion, name: &str, count: i32) -> i32 {
    let packet = packets
        .iter()
        .find(|p| p.id == Wire::PlayAddEntity.id(version))
        .unwrap();
    let mut cur = Cursor::new(&packet.body);
    let id = read_varint(&mut cur).unwrap();
    assert!(id > 392);
    cur.set_position(cur.position() + 16); // UUID
    let lookup = match version {
        ProtocolVersion::V26_2 => bcore_registry::registry_id,
        ProtocolVersion::V26_3 => bcore_registry::registry_id_26_3,
    };
    assert_eq!(
        read_varint(&mut cur).unwrap(),
        lookup("ENTITY_TYPE", "minecraft:item").unwrap() as i32
    );
    let item = lookup("ITEM", name).unwrap() as i32;
    let mut metadata = ids(&[id, 8, 7, count, item, 0, 0]);
    metadata.push(255);
    assert!(contains(
        packets,
        Wire::PlaySetEntityData.id(version),
        &metadata
    ));
    id
}

fn layout(version: ProtocolVersion) -> (Fixture, BlockPos) {
    // Legacy capture joins at (10,-4); native 777 joins at the origin.
    let z = if version == ProtocolVersion::V26_2 {
        -6
    } else {
        5
    };
    let target = BlockPos::new(6, 65, z);
    let fixture = Fixture::with_layout(version, |pos, column| {
        if pos == (0, target.chunk().z) {
            column.set(6, 65, z.rem_euclid(16) as usize, DIRT);
        }
    });
    (fixture, target)
}

#[test]
fn poplar_log_survives_restart_on_x_axis_then_drops_once() {
    let version = ProtocolVersion::V26_3;
    let (fixture, base) = layout(version);
    let target = BlockPos::new(5, 65, 5);
    let state = bcore_registry::remap_26_3_state_to_worldgen(166).unwrap();
    let live = fixture.live();
    let mut miner = Client::join_version(live.address, "Builder", 11, true, version);
    miner.move_to(4.5, 65., 5.5);
    miner.command("give @s poplar_log");
    miner.place(base, 4, 0, [0., 0.5, 0.5], false, 1);
    miner.ack(1);
    assert!(contains(
        &miner.seen,
        Wire::PlayBlockUpdate.id(version),
        &[packed(target).as_slice(), &ids(&[166])].concat()
    ));
    drop(miner);
    live.stop();
    assert_eq!(fixture.read(target), state);
    let restart = fixture.live();
    let mut miner = Client::join_version(restart.address, "Builder", 11, true, version);
    let mut viewer = Client::join_version(restart.address, "Viewer", 12, true, version);
    viewer.mode(3);
    viewer.move_to(4.5, 65., 5.5);
    miner.clear();
    miner.action(0, target, 2);
    miner.ack(2);
    assert!(viewer.wait(|ps| cracks(ps, target, 9)));
    miner.action(2, target, 3);
    miner.action(2, target, 4);
    miner.ack(4);
    assert!(miner.wait(|ps| ps
        .iter()
        .any(|p| p.id == Wire::PlayTakeItemEntity.id(version))));
    spawn(&miner.seen, version, "minecraft:poplar_log", 1);
    assert_eq!(
        miner
            .seen
            .iter()
            .filter(|p| p.id == Wire::PlayAddEntity.id(version))
            .count(),
        1
    );
    drop((miner, viewer));
    restart.stop();
    assert_eq!(fixture.read(target), AIR);
}

fn mine_pickup_place(version: ProtocolVersion) {
    let (fixture, target) = layout(version);
    let live = fixture.live();
    let wire = |p: Wire| p.id(version);
    let mut miner = Client::join_version(live.address, "Builder", 11, true, version);
    let mut viewer = Client::join_version(live.address, "Viewer", 12, true, version);
    let z = if version == ProtocolVersion::V26_2 {
        -4.5
    } else {
        4.5
    };
    miner.move_to(6.5, 65., z);
    viewer.mode(3);
    viewer.move_to(6.5, 65., z);
    miner.clear();
    viewer.clear();
    miner.action(0, target, 1);
    miner.ack(1);
    if version == ProtocolVersion::V26_3 {
        let mut change = vec![1];
        change.extend(packed(target));
        change.extend([5, 2]);
        miner.send(bcore_protocol::blocks::packets::SB_PLAYER_ACTION, &change);
        miner.ack(2);
        assert!(
            viewer.wait(|ps| ps.iter().any(|p| p.id == wire(Wire::PlayLevelEvent)
                && p.body
                    .ends_with(&[packed(target).as_slice(), &[0, 0, 0, 5, 0]].concat())))
        );
    }
    // Wait for actual server progress, independent of CPU speed and TCP timing.
    assert!(viewer.wait(|packets| cracks(packets, target, 9)));
    assert_eq!(fixture.read(target), DIRT);
    miner.action(2, target, 3);
    miner.action(2, target, 4);
    miner.ack(4);
    assert_eq!(fixture.read(target), AIR);
    assert!(miner.wait(|ps| ps.iter().any(|p| p.id == wire(Wire::PlayRemoveEntities))));
    assert!(viewer.wait(|ps| ps.iter().any(|p| p.id == wire(Wire::PlayRemoveEntities))));
    let id = spawn(&miner.seen, version, "minecraft:dirt", 1);
    assert_eq!(spawn(&viewer.seen, version, "minecraft:dirt", 1), id);
    for client in [&miner, &viewer] {
        assert_eq!(
            client
                .seen
                .iter()
                .filter(|p| p.id == wire(Wire::PlayAddEntity))
                .count(),
            1
        );
        assert!(client
            .seen
            .iter()
            .any(|p| p.id == wire(Wire::PlayTeleportEntity) && p.body.starts_with(&ids(&[id]))));
        assert!(contains(
            &client.seen,
            wire(Wire::PlayRemoveEntities),
            &ids(&[1, id])
        ));
        assert!(contains(
            &client.seen,
            wire(Wire::PlayBlockUpdate),
            &[packed(target).as_slice(), &[0]].concat()
        ));
    }
    assert!(cracks(&viewer.seen, target, 255));
    assert!(!viewer
        .seen
        .iter()
        .any(|p| p.id == wire(Wire::PlayTakeItemEntity)));
    assert!(contains(
        &miner.seen,
        wire(Wire::PlayTakeItemEntity),
        &ids(&[id, 392, 1])
    ));
    let mut menu = vec![0, 2, 46];
    menu.extend([0; 36]);
    menu.extend([1, 55, 0, 0]); // one dirt in hotbar 0
    menu.extend([0; 10]);
    assert!(contains(
        &miner.seen,
        wire(Wire::PlayContainerSetContent),
        &menu
    ));

    let base = BlockPos::new(8, 64, target.z);
    let placed = BlockPos::new(base.x, 65, base.z);
    miner.clear();
    miner.place(base, 1, 0, [0.5, 1., 0.5], false, 5);
    miner.ack(5);
    assert!(contains(
        &miner.seen,
        wire(Wire::PlaySetPlayerInventory),
        &[0, 0]
    ));
    assert_eq!(fixture.read(placed), DIRT);
    let session = miner.session;
    drop((viewer, miner));
    live.stop();

    let saved = fixture.bytes();
    let restart = fixture.live();
    let client = Client::join_version(restart.address, "Builder", 11, true, version);
    assert_ne!(client.session, session);
    let (x, z) = (target.chunk().x, target.chunk().z);
    let column = fixture.store.load(x, z).unwrap().unwrap();
    assert_eq!(
        column.get(6, 65, target.z.rem_euclid(16) as usize),
        Some(AIR)
    );
    assert_eq!(
        column.get(8, 65, target.z.rem_euclid(16) as usize),
        Some(DIRT)
    );
    let expected = match version {
        ProtocolVersion::V26_2 => column.encode_payload(x, z),
        ProtocolVersion::V26_3 => bcore_protocol::chunk_26_3::encode_payload_26_3(&column, x, z),
    };
    assert!(contains(
        &client.seen,
        wire(Wire::PlayLevelChunkWithLight),
        &expected
    ));
    drop(client);
    restart.stop();
    assert_eq!(fixture.bytes(), saved);
}

#[test]
fn survival_mine_pickup_place_restart_776() {
    mine_pickup_place(ProtocolVersion::V26_2);
}

#[test]
fn survival_mine_pickup_place_restart_777() {
    mine_pickup_place(ProtocolVersion::V26_3);
}

#[test]
fn early_stop_abort_slot_change_mode_change_and_unloaded_target_do_not_pay_out() {
    let v = ProtocolVersion::V26_3;
    let (fixture, target) = layout(v);
    let live = fixture.live();
    let before = fixture.bytes();
    let mut miner = Client::join_version(live.address, "Builder", 1, true, v);
    let mut viewer = Client::join_version(live.address, "Viewer", 2, true, v);
    miner.move_to(6.5, 65., 4.5);
    miner.action(0, target, 1);
    miner.action(2, target, 2);
    miner.ack(2);
    for (i, cause) in ["abort", "slot", "spectator"].into_iter().enumerate() {
        viewer.clear();
        let seq = 3 + i as i32 * 3;
        miner.action(0, target, seq);
        miner.ack(seq);
        assert!(viewer.wait(|ps| cracks(ps, target, 9)));
        match cause {
            "abort" => miner.action(1, target, seq + 1),
            "slot" => miner.carried(3),
            _ => miner.mode(3),
        }
        if cause == "spectator" {
            miner.mode(0);
        }
        miner.action(2, target, seq + 2);
        miner.ack(seq + 2);
        let overlay = viewer
            .seen
            .iter()
            .find(|p| p.id == CB_BLOCK_DESTRUCTION && p.body.last() == Some(&9))
            .unwrap()
            .body
            .clone();
        let mut cleared = overlay;
        *cleared.last_mut().unwrap() = 255;
        assert!(
            viewer.wait(|ps| contains(ps, CB_BLOCK_DESTRUCTION, &cleared)),
            "{cause}"
        );
        assert_eq!(fixture.read(target), DIRT, "{cause}");
    }
    for action in [0, 2] {
        miner.action(action, BlockPos::new(2000, 65, 5), 20 + i32::from(action));
    }
    miner.ack(22);
    assert!(!miner.seen.iter().any(|p| p.id == Wire::PlayAddEntity.id(v)));
    assert_eq!(fixture.bytes(), before);
    assert_eq!(fixture.store.saved_chunks().unwrap().len(), 9);
    drop((miner, viewer));
    live.stop();
}

#[test]
fn throw_from_hotbar_and_menu_tracks_late_viewers_and_removes_retired_views() {
    let v = ProtocolVersion::V26_3;
    let wire = |p: Wire| p.id(v);
    let (fixture, _) = layout(v);
    let live = fixture.live();
    let mut owner = Client::join_version(live.address, "Builder", 1, true, v);
    owner.mode(1);
    owner.move_to(3.5, 65., 4.5);
    owner.hotbar(0, "minecraft:diamond_block");
    owner.mode(0);
    owner.action(4, BlockPos::new(0, 0, 0), 0);
    assert!(owner.wait(|ps| ps.iter().any(|p| p.id == wire(Wire::PlaySetEntityData))));
    let id = spawn(&owner.seen, v, "minecraft:diamond_block", 1);
    assert!(contains(
        &owner.seen,
        wire(Wire::PlaySetPlayerInventory),
        &[0, 63, 0x81, 1, 0, 0]
    ));
    let mut viewer = Client::join_version(live.address, "Viewer", 2, true, v);
    assert!(viewer.wait(|ps| ps.iter().any(|p| p.id == wire(Wire::PlaySetEntityData))));
    assert_eq!(spawn(&viewer.seen, v, "minecraft:diamond_block", 1), id);
    viewer.confirm_teleports = false;
    viewer.command("tp 1024 65 0");
    assert!(viewer.wait(|ps| contains(ps, wire(Wire::PlayRemoveEntities), &ids(&[1, id]))));
    owner.clear();
    // Keep the two stacks outside merge range. Both still fit inside the
    // player's pickup bounds from the midpoint after landing.
    owner.move_to(5., 65., 4.5);
    let throw_slot = [0, 1, 0, 36, 1, 4, 0, 0];
    owner.send(SB_CONTAINER_CLICK, &throw_slot);
    owner.send(SB_CONTAINER_CLICK, &throw_slot);
    assert!(owner.wait(
        |ps| ps.iter().any(|p| p.id == wire(Wire::PlaySetEntityData))
            && ps
                .iter()
                .filter(|p| p.id == wire(Wire::PlayContainerSetContent))
                .count()
                == 2
    ));
    let second = spawn(&owner.seen, v, "minecraft:diamond_block", 63);
    assert_ne!(second, id);
    assert_eq!(
        owner
            .seen
            .iter()
            .filter(|p| p.id == wire(Wire::PlayAddEntity))
            .count(),
        1
    );
    owner.move_to(4.25, 65., 7.5);
    assert!(owner.wait(
        |ps| contains(ps, wire(Wire::PlayTakeItemEntity), &ids(&[id, 392, 1]))
            && contains(ps, wire(Wire::PlayTakeItemEntity), &ids(&[second, 392, 63]))
    ));
    let mut menu = vec![0, 4, 46];
    menu.extend([0; 36]);
    menu.extend([64, 0x81, 1, 0, 0]);
    menu.extend([0; 10]);
    assert!(owner.wait(|ps| contains(ps, wire(Wire::PlayContainerSetContent), &menu)));
    assert!(
        !viewer.collect(std::time::Duration::from_millis(100), |ps| ps.iter().any(
            |p| p.id == wire(Wire::PlayAddEntity) && p.body.starts_with(&ids(&[second]))
        ))
    );
    drop((owner, viewer));
    live.stop();
}
