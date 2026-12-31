//! Live staged 26.3 runtime join: protocol 777 handshake, configuration,
//! play login, spawn position and 26.3 chunk streaming on a fresh 26.3 world.

use std::io::{Cursor, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bcore_protocol::chunk_26_3::decode_payload_26_3;
use bcore_protocol::chunk_store::{ChunkStore, ChunkStoreVersion};
use bcore_protocol::packet::{read_frame, read_varint, write_packet, write_string};
use bcore_protocol::protocol::{Packet, ProtocolVersion};
use bcore_protocol::protocol_26_3 as p;
use bcore_protocol::server;
use bcore_protocol::shared::{ServerState, SharedServer};
use bcore_protocol::world_state::World;

const SEED: i64 = 846692123413862008;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bcore-26-3-join-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn send(stream: &mut TcpStream, id: i32, payload: &[u8]) {
    let mut frame = Vec::new();
    write_packet(&mut frame, id, payload);
    stream.write_all(&frame).unwrap();
}

fn receive(stream: &mut TcpStream, target: Packet) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "missing {target:?}");
        let (id, data) = read_frame(stream).unwrap();
        if id == target.id(ProtocolVersion::V26_3) {
            return data;
        }
        if id == Packet::PlayKeepAliveClientbound.id(ProtocolVersion::V26_3) {
            send(
                stream,
                Packet::PlayKeepAliveServerbound.id(ProtocolVersion::V26_3),
                &data,
            );
        }
    }
}

fn inventory_exchange(stream: &mut TcpStream) {
    let id = |p: Packet| p.id(ProtocolVersion::V26_3);
    let slot = |count| {
        if count == 0 {
            vec![0]
        } else {
            vec![count, 0x81, 1, 0, 0]
        }
    }; // diamond block: 129 in 777, 127 in 776
    let content = |state, main, hotbar, cursor| {
        let mut bytes = vec![0, state, 46];
        for i in 0..46 {
            bytes.extend(slot(match i {
                9 => main,
                36 => hotbar,
                _ => 0,
            }));
        }
        bytes.extend(slot(cursor));
        bytes
    };
    send(stream, id(Packet::PlayPlayerLoaded), &[]);
    send(stream, id(Packet::PlayChangeGameMode), &[1]);
    assert_eq!(receive(stream, Packet::PlayGameEvent), [3, 63, 128, 0, 0]);
    send(
        stream,
        id(Packet::PlaySetCreativeModeSlot),
        &[0, 36, 7, 0x81, 1, 0, 0],
    );
    assert_eq!(
        receive(stream, Packet::PlaySetPlayerInventory),
        [0, 7, 0x81, 1, 0, 0]
    );
    send(stream, id(Packet::PlayChangeGameMode), &[0]);
    assert_eq!(receive(stream, Packet::PlayGameEvent), [3, 0, 0, 0, 0]);
    // Client prediction claims two full stacks. Only the right click applies.
    let split = [
        0, 1, 0, 36, 1, 0, 1, 0, 36, 1, 0x81, 1, 64, 0, 0, 1, 0x81, 1, 64, 0, 0,
    ];
    for _ in 0..2 {
        send(stream, id(Packet::PlayContainerClick), &split);
        assert_eq!(
            receive(stream, Packet::PlayContainerSetContent),
            content(2, 0, 3, 4)
        );
    }
    send(
        stream,
        id(Packet::PlayContainerClick),
        &[0, 2, 0, 9, 1, 0, 0, 0],
    );
    assert_eq!(
        receive(stream, Packet::PlayContainerSetContent),
        content(3, 1, 3, 3)
    );
    send(stream, id(Packet::PlayContainerClose), &[0]);
    assert_eq!(
        receive(stream, Packet::PlayContainerSetContent),
        content(4, 1, 6, 0)
    );
    send(
        stream,
        id(Packet::PlayContainerClick),
        &[0, 4, 0, 9, 0, 1, 0, 0],
    );
    assert_eq!(
        receive(stream, Packet::PlayContainerSetContent),
        content(5, 0, 7, 0)
    );
    send(
        stream,
        id(Packet::PlaySetCreativeModeSlot),
        &[0, 36, 64, 1, 0, 0],
    );
    assert_eq!(
        receive(stream, Packet::PlaySetPlayerInventory),
        [0, 7, 0x81, 1, 0, 0]
    );
}

fn drain_for(stream: &mut TcpStream, duration: Duration) {
    stream
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        if read_frame(stream).is_err() {
            break;
        }
    }
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
}

#[test]
fn live_26_3_server_accepts_777_and_streams_26_3_chunks() {
    let dir = temp_dir("live");
    let store = ChunkStore::at_26_3(&dir);
    store.prepare_world(SEED).unwrap();
    let world = World::open(SEED, store).unwrap();
    assert_eq!(world.version(), ChunkStoreVersion::V26_3);
    let state = Arc::new(ServerState::with_world(world).with_view_distance(1));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let owned = SharedServer::clone(&state);
    let worker = thread::spawn(move || server::run_with_state_26_3(listener, owned));

    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
        .write_all(&p::encode_handshake_26_3("127.0.0.1", address.port(), 2))
        .unwrap();
    stream
        .write_all(&p::encode_login_hello_26_3("NativeServer", &[0x22; 16]))
        .unwrap();
    let (id, data) = read_frame(&mut stream).unwrap();
    assert_eq!(id, Packet::LoginFinished.id(ProtocolVersion::V26_3));
    let success = p::decode_login_success(&data).unwrap();
    assert_eq!(success.name, "NativeServer");
    assert_eq!(success.uuid, [0x22; 16]);
    send(&mut stream, 3, &[]);

    let mut brand = Vec::new();
    write_string("minecraft:brand", &mut brand);
    write_string("vanilla", &mut brand);
    send(
        &mut stream,
        Packet::ConfigCustomPayloadServerbound.id(ProtocolVersion::V26_3),
        &brand,
    );
    let mut settings = Vec::new();
    write_string("en_us", &mut settings);
    settings.extend_from_slice(&[8, 0, 1, 127, 1, 0, 1, 0]);
    send(
        &mut stream,
        Packet::ConfigClientInformation.id(ProtocolVersion::V26_3),
        &settings,
    );

    let mut registry_count = 0;
    let mut saw_finish = false;
    while !saw_finish {
        let (id, data) = read_frame(&mut stream).unwrap();
        if id == Packet::ConfigSelectKnownPacksClientbound.id(ProtocolVersion::V26_3) {
            assert_eq!(id, 15);
            assert_eq!(p::decode_known_packs(&data).unwrap().len(), 1);
            let response = p::encode_known_packs_response(&[]);
            send(
                &mut stream,
                Packet::ConfigSelectKnownPacksServerbound.id(ProtocolVersion::V26_3),
                &response,
            );
        } else if id == Packet::ConfigRegistryData.id(ProtocolVersion::V26_3) {
            registry_count += 1;
        } else if id == Packet::ConfigFinishConfigurationClientbound.id(ProtocolVersion::V26_3) {
            saw_finish = true;
        }
    }
    assert_eq!(registry_count, 32);
    send(
        &mut stream,
        Packet::ConfigFinishConfigurationServerbound.id(ProtocolVersion::V26_3),
        &[],
    );

    let (id, data) = read_frame(&mut stream).unwrap();
    assert_eq!(id, Packet::PlayLogin.id(ProtocolVersion::V26_3));
    let login = p::decode_play_login_payload(&data).unwrap();
    assert_eq!(login.max_players, 20);
    assert_eq!(login.chunk_radius, 1);
    assert_eq!(login.simulation_distance, 1);
    let (id, data) = read_frame(&mut stream).unwrap();
    assert_eq!(id, Packet::PlayPlayerPosition.id(ProtocolVersion::V26_3));
    let position = p::decode_player_position(&data).unwrap();
    assert_eq!(position.teleport_id, 1);
    stream
        .write_all(&p::encode_accept_teleportation(
            &position.accept_teleportation(),
        ))
        .unwrap();

    let mut saw_batch_start = false;
    let mut load_start = false;
    let mut inventory = false;
    let mut held = false;
    let mut experience = false;
    let mut chunks = 0usize;
    let mut saw_batch_finished = false;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !(chunks > 0 && saw_batch_finished) {
        assert!(
            Instant::now() < deadline,
            "initial 26.3 chunk batch timeout"
        );
        let (id, data) = read_frame(&mut stream).unwrap();
        match id {
            x if x == Packet::PlayChangeDifficulty.id(ProtocolVersion::V26_3) => {
                assert_eq!(data, [1, 0]);
            }
            x if x == Packet::PlayGameEvent.id(ProtocolVersion::V26_3) => {
                assert_eq!(data, [13, 0, 0, 0, 0]);
                load_start = true;
            }
            x if x == Packet::PlaySetHeldSlot.id(ProtocolVersion::V26_3) => {
                assert_eq!(data, [0]);
                held = true;
            }
            x if x == Packet::PlayContainerSetContent.id(ProtocolVersion::V26_3) => {
                assert_eq!(data, p::play_frames()[21].1);
                inventory = true;
            }
            x if x == Packet::PlaySetExperience.id(ProtocolVersion::V26_3) => {
                assert!(!experience, "duplicate XP at login");
                assert_eq!((id, data), p::play_frames()[26]);
                experience = true;
            }
            x if x == Packet::PlayChunkBatchStart.id(ProtocolVersion::V26_3) => {
                assert!(load_start && inventory && held && experience);
                saw_batch_start = true;
            }
            x if x == Packet::PlayLevelChunkWithLight.id(ProtocolVersion::V26_3) => {
                let decoded = decode_payload_26_3(&data).expect("streamed 26.3 chunk");
                assert_eq!(decoded.sections.len(), 24);
                chunks += 1;
            }
            x if x == Packet::PlayChunkBatchFinished.id(ProtocolVersion::V26_3) => {
                let mut cur = Cursor::new(data.as_slice());
                assert_eq!(read_varint(&mut cur).unwrap() as usize, chunks);
                saw_batch_finished = true;
            }
            x if x == Packet::PlaySetChunkCacheCenter.id(ProtocolVersion::V26_3)
                || x == Packet::PlaySystemChat.id(ProtocolVersion::V26_3)
                || x == Packet::PlayPlayerChat.id(ProtocolVersion::V26_3)
                || x == Packet::PlaySetTime.id(ProtocolVersion::V26_3)
                || x == Packet::PlaySetHealth.id(ProtocolVersion::V26_3)
                || x == Packet::PlayCommands.id(ProtocolVersion::V26_3)
                || x == Packet::PlayPlayerAbilities.id(ProtocolVersion::V26_3)
                || x == Packet::PlayPlayerInfoUpdate.id(ProtocolVersion::V26_3)
                || x == Packet::PlayEntityEvent.id(ProtocolVersion::V26_3) => {}
            other => panic!("unexpected play packet id {other} 0x{other:02x}"),
        }
    }
    assert!(saw_batch_start);
    assert!(chunks > 0);
    assert_eq!(state.player_count(), 1);
    assert!(state
        .player_names()
        .iter()
        .any(|name| name == "NativeServer"));

    // Drain the initial join/welcome traffic before exercising shared chat/commands.
    drain_for(&mut stream, Duration::from_millis(250));

    let mut chat_payload = Vec::new();
    write_string("hello 26.3", &mut chat_payload);
    send(
        &mut stream,
        Packet::PlayChat.id(ProtocolVersion::V26_3),
        &chat_payload,
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "player_chat reply timeout");
        let (id, _) = read_frame(&mut stream).unwrap();
        if id == Packet::PlayPlayerChat.id(ProtocolVersion::V26_3) {
            break;
        }
    }

    drain_for(&mut stream, Duration::from_millis(250));
    let mut command_payload = Vec::new();
    write_string("list", &mut command_payload);
    send(
        &mut stream,
        Packet::PlayChatCommand.id(ProtocolVersion::V26_3),
        &command_payload,
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut list_reply = false;
    while !list_reply {
        assert!(Instant::now() < deadline, "command reply timeout");
        let (id, data) = read_frame(&mut stream).unwrap();
        if id == Packet::PlaySystemChat.id(ProtocolVersion::V26_3)
            && data
                .windows(b"NativeServer".len())
                .any(|w| w == b"NativeServer")
        {
            list_reply = true;
        }
    }

    state.add_op("NativeServer");
    inventory_exchange(&mut stream);
    drop(stream);
    state.request_shutdown();
    worker.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
