//! Native 26.3 handshake/login/configuration/play round-trip over TCP.
//!
//! The server side replays the byte-for-byte captured configuration bootstrap
//! and first play batch from the verified vanilla 26.3 server; the client side
//! speaks the staged protocol 777 codecs.

use std::io::{Cursor, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use bcore_protocol::join::read_login_start;
use bcore_protocol::packet::{read_frame, read_varint, write_packet};
use bcore_protocol::protocol::{Direction, Packet, PacketState, ProtocolVersion};
use bcore_protocol::protocol_26_3 as p;
use bcore_protocol::status::{read_handshake, NextState};

const VERSION: ProtocolVersion = ProtocolVersion::V26_3;

fn write_frame(stream: &mut TcpStream, packet_id: i32, payload: &[u8]) {
    let mut frame = Vec::new();
    write_packet(&mut frame, packet_id, payload);
    stream.write_all(&frame).expect("send frame");
}

fn send_captured(stream: &mut TcpStream, frame: &(i32, Vec<u8>)) {
    write_frame(stream, frame.0, &frame.1);
}

#[test]
fn native_26_3_handshake_configuration_and_play_round_trip() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let address = listener.local_addr().expect("address");
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept client");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .unwrap();

        let (id, data) = read_frame(&mut stream).expect("handshake frame");
        assert_eq!(id, Packet::HandshakeIntention.id(VERSION));
        let mut cur = Cursor::new(data.as_slice());
        let handshake = read_handshake(&mut cur).expect("handshake");
        assert_eq!(cur.position() as usize, data.len());
        assert_eq!(handshake.protocol_version, 777);
        assert_eq!(handshake.server_address, "127.0.0.1");
        assert_eq!(handshake.server_port, address.port());
        assert_eq!(handshake.next_state, NextState::Login);

        let (id, data) = read_frame(&mut stream).expect("login hello");
        assert_eq!(id, Packet::LoginHello.id(VERSION));
        let mut cur = Cursor::new(data.as_slice());
        let (name, uuid) = read_login_start(&mut cur).expect("login hello payload");
        assert_eq!(cur.position() as usize, data.len());
        assert_eq!(name, "Native777");
        assert_eq!(uuid, [0x11; 16]);

        let success = p::LoginSuccess {
            uuid,
            name,
            properties: Vec::new(),
            session_id: [0x5a; 16],
        };
        stream
            .write_all(&p::encode_login_success(&success))
            .expect("login success");
        let (id, data) = read_frame(&mut stream).expect("login acknowledged");
        assert_eq!(id, Packet::LoginAcknowledged.id(VERSION));
        assert!(data.is_empty());

        let select_id = Packet::ConfigSelectKnownPacksClientbound.id(VERSION);
        let response_id = Packet::ConfigSelectKnownPacksServerbound.id(VERSION);
        let finish_id = Packet::ConfigFinishConfigurationClientbound.id(VERSION);
        for frame in p::config_frames() {
            send_captured(&mut stream, frame);
            if frame.0 == select_id {
                let (id, data) = read_frame(&mut stream).expect("known packs response");
                assert_eq!(id, response_id);
                assert!(p::decode_known_packs(&data).unwrap().is_empty());
            }
            if frame.0 == finish_id {
                assert!(frame.1.is_empty());
            }
        }
        let (id, data) = read_frame(&mut stream).expect("finish configuration ack");
        assert_eq!(id, Packet::ConfigFinishConfigurationServerbound.id(VERSION));
        assert!(data.is_empty());

        let play_frames = p::play_frames();
        let login = p::decode_play_login_payload(&play_frames[0].1).expect("native play login");
        stream
            .write_all(&p::encode_play_login(&login))
            .expect("play login");
        let position = p::decode_player_position(&play_frames[9].1).expect("native position");
        stream
            .write_all(&p::encode_player_position(&position))
            .expect("player position");
        let (id, data) = read_frame(&mut stream).expect("accept teleportation");
        assert_eq!(id, Packet::PlayAcceptTeleportation.id(VERSION));
        assert_eq!(
            p::decode_accept_teleportation(&data).unwrap(),
            position.accept_teleportation()
        );

        for index in [27, 28, 37] {
            send_captured(&mut stream, &play_frames[index]);
        }
        let (id, data) = read_frame(&mut stream).expect("chunk batch received");
        assert_eq!(id, Packet::PlayChunkBatchReceived.id(VERSION));
        assert_eq!(p::decode_chunk_batch_received(&data).unwrap(), 25.0);
    });

    let mut stream = TcpStream::connect(address).expect("connect server");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
        .write_all(&p::encode_handshake_26_3("127.0.0.1", address.port(), 2))
        .expect("send handshake");
    stream
        .write_all(&p::encode_login_hello_26_3("Native777", &[0x11; 16]))
        .expect("send login hello");

    let (id, data) = read_frame(&mut stream).expect("login success");
    assert_eq!(id, Packet::LoginFinished.id(VERSION));
    let success = p::decode_login_success(&data).expect("login success payload");
    assert_eq!(success.uuid, [0x11; 16]);
    assert_eq!(success.name, "Native777");
    assert_eq!(success.session_id, [0x5a; 16]);
    write_frame(&mut stream, Packet::LoginAcknowledged.id(VERSION), &[]);

    let mut registry_count = 0;
    let mut saw_select = false;
    let mut saw_tags = false;
    let mut saw_finish = false;
    while !saw_finish {
        let (id, data) = read_frame(&mut stream).expect("configuration frame");
        if id == Packet::ConfigSelectKnownPacksClientbound.id(VERSION) {
            assert_eq!(id, 15);
            let packs = p::decode_known_packs(&data).expect("known packs");
            assert_eq!(
                packs,
                vec![p::KnownPack {
                    namespace: "minecraft".to_owned(),
                    id: "core".to_owned(),
                    version: "26.3".to_owned(),
                }]
            );
            saw_select = true;
            let response = p::encode_known_packs_response(&[]);
            write_frame(
                &mut stream,
                Packet::ConfigSelectKnownPacksServerbound.id(VERSION),
                &response,
            );
        } else if id == Packet::ConfigRegistryData.id(VERSION) {
            registry_count += 1;
        } else if id == Packet::ConfigUpdateTags.id(VERSION) {
            saw_tags = true;
        } else if id == Packet::ConfigFinishConfigurationClientbound.id(VERSION) {
            assert!(data.is_empty());
            saw_finish = true;
        } else {
            assert!(
                VERSION
                    .catalog()
                    .name(PacketState::Configuration, Direction::Clientbound, id)
                    .is_some(),
                "unexpected configuration packet id 0x{id:02x}"
            );
        }
    }
    assert_eq!(registry_count, 32);
    assert!(saw_select);
    assert!(saw_tags);
    write_frame(
        &mut stream,
        Packet::ConfigFinishConfigurationServerbound.id(VERSION),
        &[],
    );

    let (id, data) = read_frame(&mut stream).expect("play login");
    assert_eq!(id, 50);
    let login = p::decode_play_login_payload(&data).expect("play login payload");
    assert_eq!(login.entity_id, 45);
    assert_eq!(
        login.hashed_seed,
        bcore_protocol::join::hashed_seed(846692123413862008)
    );

    let (id, data) = read_frame(&mut stream).expect("player position");
    assert_eq!(id, 73);
    let position = p::decode_player_position(&data).expect("position payload");
    assert_eq!(position.teleport_id, 1);
    stream
        .write_all(&p::encode_accept_teleportation(
            &position.accept_teleportation(),
        ))
        .expect("accept teleportation");

    let mut saw_batch_start = false;
    let mut chunks = 0;
    let mut saw_batch_finished = false;
    while !saw_batch_finished {
        let (id, data) = read_frame(&mut stream).expect("play frame");
        if id == Packet::PlayChunkBatchStart.id(VERSION) {
            assert!(data.is_empty());
            saw_batch_start = true;
        } else if id == Packet::PlayLevelChunkWithLight.id(VERSION) {
            assert!(data.len() > 100);
            chunks += 1;
        } else if id == Packet::PlayChunkBatchFinished.id(VERSION) {
            let mut cur = Cursor::new(data.as_slice());
            assert_eq!(read_varint(&mut cur).expect("batch size"), 9);
            assert_eq!(cur.position() as usize, data.len());
            saw_batch_finished = true;
        }
    }
    assert!(saw_batch_start);
    assert_eq!(chunks, 1, "server sent one captured chunk sample");
    stream
        .write_all(&p::encode_chunk_batch_received(25.0))
        .expect("chunk batch received");

    server.join().expect("server thread");
}
