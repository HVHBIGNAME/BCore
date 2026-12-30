//! Protocol 777 (Minecraft 26.3) offline join path.
//!
//! Login and configuration use the native 26.3 bootstrap; after play login the
//! shared server gameplay/chat/command/entity loop runs through [`Stream26_3`],
//! which translates its internal 26.2 frame pipeline to 26.3 on the wire.

use std::io::{Cursor, Write};
use std::net::TcpStream;

use crate::packet::{read_frame, write_packet, PacketError};
use crate::protocol::{Packet, ProtocolVersion};
use crate::protocol_26_3::{
    config_frames, decode_known_packs, encode_login_success, encode_play_login,
    encode_player_position, LoginSuccess, PlayLogin, PlayerPosition,
};
use crate::protocol_stream::Stream26_3;
use crate::shared::SharedServer;
use crate::world::PlayerView;

const VERSION: ProtocolVersion = ProtocolVersion::V26_3;
const MAX_PLAYERS: i32 = 20;
const SEA_LEVEL: i32 = 63;

/// A client may send its settings and brand as soon as it enters configuration.
/// Limit unsolicited frames while preserving the order of protocol transitions.
fn config_response(stream: &mut TcpStream, expected: Packet) -> Result<Vec<u8>, PacketError> {
    for _ in 0..16 {
        let (id, data) = read_frame(stream)?;
        if id == expected.id(VERSION) {
            return Ok(data);
        }
        if id == Packet::ConfigClientInformation.id(VERSION) && data.len() <= 1024 {
            continue;
        }
        if id == Packet::ConfigCustomPayloadServerbound.id(VERSION) && data.len() <= 32_767 {
            let mut cur = Cursor::new(data.as_slice());
            crate::packet::read_string(&mut cur, 32767)?;
            continue;
        }
        return Err(PacketError::UnexpectedPacket(id));
    }
    Err(PacketError::Malformed("too many configuration frames"))
}

fn config_replay(stream: &mut TcpStream) -> Result<(), PacketError> {
    let select_id = Packet::ConfigSelectKnownPacksClientbound.id(VERSION);
    for (pid, payload) in config_frames() {
        let mut out = Vec::new();
        write_packet(&mut out, *pid, payload);
        stream.write_all(&out)?;
        if *pid == select_id {
            let data = config_response(stream, Packet::ConfigSelectKnownPacksServerbound)?;
            let _ = decode_known_packs(&data)?;
        }
    }
    let data = config_response(stream, Packet::ConfigFinishConfigurationServerbound)?;
    if !data.is_empty() {
        return Err(PacketError::Malformed(
            "configuration acknowledgement must be empty",
        ));
    }
    Ok(())
}

/// Drive an offline 26.3 join for an already-handshaken stream.
pub fn run_login_and_join(
    stream: &mut TcpStream,
    server: &SharedServer,
) -> Result<(), PacketError> {
    let (packet_id, data) = read_frame(stream)?;
    if packet_id != Packet::LoginHello.id(VERSION) {
        return Err(PacketError::UnexpectedPacket(packet_id));
    }
    let mut cursor = Cursor::new(data);
    let (name, uuid) = crate::join::read_login_start(&mut cursor)?;
    if cursor.position() != cursor.get_ref().len() as u64 {
        return Err(PacketError::Malformed("trailing login-start payload"));
    }
    println!("[BCore] 26.3 join: {name} (offline)");
    let success = LoginSuccess {
        uuid,
        name: name.clone(),
        properties: Vec::new(),
        session_id: *server.session_id(),
    };
    stream.write_all(&encode_login_success(&success))?;
    let (pid, data) = read_frame(stream)?;
    if pid != Packet::LoginAcknowledged.id(VERSION) {
        return Err(PacketError::UnexpectedPacket(pid));
    }
    if !data.is_empty() {
        return Err(PacketError::Malformed(
            "login acknowledgement must be empty",
        ));
    }
    config_replay(stream)?;
    eprintln!("[BCore] 26.3 configuration replay done");

    let world = server.world();
    let (spawn_x, spawn_y, spawn_z) = world
        .try_land_spawn(0, 0)
        .map_err(|error| PacketError::Io(std::io::Error::other(error)))?;
    let mut view =
        PlayerView::new(spawn_x, spawn_y, spawn_z).with_view_distance(server.view_distance());
    let login = PlayLogin {
        entity_id: crate::join::PLAY_LOGIN_ENTITY_ID,
        hardcore: false,
        dimensions: vec![
            "minecraft:overworld".to_owned(),
            "minecraft:the_end".to_owned(),
            "minecraft:the_nether".to_owned(),
        ],
        max_players: MAX_PLAYERS,
        chunk_radius: server.view_distance(),
        simulation_distance: server.view_distance(),
        reduced_debug_info: false,
        show_death_screen: true,
        limited_crafting: false,
        dimension_type: 0,
        dimension_name: "minecraft:overworld".to_owned(),
        hashed_seed: crate::join::hashed_seed(world.seed()),
        game_mode: view.game_mode.id() as u8,
        previous_game_mode: None,
        debug_world: false,
        flat_world: false,
        last_death_location: None,
        portal_cooldown: 0,
        sea_level: SEA_LEVEL,
        online_mode: false,
        enforces_secure_chat: false,
    };
    stream.write_all(&encode_play_login(&login))?;
    let position = PlayerPosition {
        teleport_id: 1,
        x: spawn_x,
        y: spawn_y,
        z: spawn_z,
        delta_x: 0.0,
        delta_y: 0.0,
        delta_z: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        relatives: 0,
    };
    stream.write_all(&encode_player_position(&position))?;
    view.expect_teleport(1);

    let mut wrapped = Stream26_3::new(stream);
    let handle = server.join(&name, uuid);
    let result = (|| -> Result<(), PacketError> {
        crate::join::send_join_state(&mut wrapped, &view, server, &handle)?;
        // These native join signals precede the first terrain batch. In
        // particular, the client waits for LEVEL_CHUNKS_LOAD_START (13).
        let mut held = Vec::new();
        write_packet(
            &mut held,
            Packet::PlaySetHeldSlot.id(ProtocolVersion::V26_2),
            &[0],
        );
        wrapped.write_all(&held)?;
        wrapped.write_all(&crate::gameplay::encode_game_state_change(13, 0.0))?;
        wrapped.write_all(&crate::blocks::packets::initial_inventory())?;
        crate::join::announce_join(server, &handle);
        let requests = server.world().payload_stream();
        let sent = crate::join::stream_initial_chunks(
            &mut wrapped,
            &mut view,
            server,
            &handle,
            &requests,
        )?;
        crate::join::play_loop(&mut wrapped, &mut view, server, &handle, sent, &requests)
    })();
    server.leave(handle.id);
    crate::join::announce_leave(server, &handle);
    println!(
        "[BCore] 26.3 {name} disconnected ({} online)",
        server.player_count()
    );
    result
}
