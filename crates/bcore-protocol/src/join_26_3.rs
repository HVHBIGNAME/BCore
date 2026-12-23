//! Staged protocol 777 (Minecraft 26.3) offline join path.
//!
//! This path is selected by [`crate::server::run_with_state_26_3`] and is
//! separate from the active 26.2 join flow. It replays the authenticated 26.3
//! configuration bootstrap, writes 26.3 play frames and streams the 26.3-encoded
//! chunk payloads from a 26.3-identified world. Full shared gameplay/chat and
//! entity integration remains on the 26.2 path until their codecs are ported.

use std::collections::BTreeSet;
use std::io::{Cursor, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use bcore_core::varint::encode_varint;

use crate::commands::bcore_command_tree;
use crate::gameplay::{
    encode_abilities_for, encode_full_health, encode_player_info_add, encode_update_time,
    ClockUpdate, GameMode, CLOCK_END, CLOCK_OVERWORLD,
};
use crate::packet::{read_frame, write_packet, PacketError};
use crate::protocol::{Packet, ProtocolVersion};
use crate::protocol_26_3::{
    config_frames, decode_accept_teleportation, decode_chunk_batch_received, decode_known_packs,
    encode_login_success, encode_play_login, encode_player_position, LoginSuccess, PlayLogin,
    PlayerPosition,
};
use crate::shared::SharedServer;

const VERSION: ProtocolVersion = ProtocolVersion::V26_3;
const PLAYER_ENTITY_ID: i32 = 392;
const MAX_PLAYERS: i32 = 20;
const SEA_LEVEL: i32 = 63;
const VIEW_LOOKAHEAD: usize = 8;
const CHUNK_BATCH_LIMIT: usize = 4;

fn reframe(frame: &[u8], packet: Packet) -> Result<Vec<u8>, PacketError> {
    let mut cur = Cursor::new(frame);
    let (_, payload) = read_frame(&mut cur)?;
    if cur.position() as usize != frame.len() {
        return Err(PacketError::Malformed("trailing source frame bytes"));
    }
    let mut out = Vec::new();
    write_packet(&mut out, packet.id(VERSION), &payload);
    Ok(out)
}

fn send_join_state(stream: &mut TcpStream, name: &str, uuid: &[u8; 16]) -> Result<(), PacketError> {
    let mut out = Vec::new();
    out.extend_from_slice(&reframe(
        &encode_abilities_for(GameMode::Survival),
        Packet::PlayPlayerAbilities,
    )?);
    out.extend_from_slice(&reframe(
        &bcore_command_tree().encode(),
        Packet::PlayCommands,
    )?);
    out.extend_from_slice(&reframe(&encode_full_health(), Packet::PlaySetHealth)?);
    out.extend_from_slice(&reframe(
        &encode_update_time(
            0,
            &[
                ClockUpdate::running(CLOCK_OVERWORLD, 0),
                ClockUpdate::running(CLOCK_END, 0),
            ],
        ),
        Packet::PlaySetTime,
    )?);
    out.extend_from_slice(&reframe(
        &encode_player_info_add(uuid, name, GameMode::Survival, 0),
        Packet::PlayPlayerInfoUpdate,
    )?);
    out.extend_from_slice(&reframe(
        &crate::gameplay::encode_permission_level(PLAYER_ENTITY_ID, 0),
        Packet::PlayEntityEvent,
    )?);
    stream.write_all(&out)?;
    Ok(())
}

fn config_replay(stream: &mut TcpStream) -> Result<(), PacketError> {
    let select_id = Packet::ConfigSelectKnownPacksClientbound.id(VERSION);
    let response_id = Packet::ConfigSelectKnownPacksServerbound.id(VERSION);
    for (pid, payload) in config_frames() {
        let mut out = Vec::new();
        write_packet(&mut out, *pid, payload);
        stream.write_all(&out)?;
        if *pid == select_id {
            let (cpid, data) = read_frame(stream)?;
            if cpid != response_id {
                return Err(PacketError::UnexpectedPacket(cpid));
            }
            decode_known_packs(&data)?;
        }
    }
    let (cpid, data) = read_frame(stream)?;
    if cpid != Packet::ConfigFinishConfigurationServerbound.id(VERSION) {
        return Err(PacketError::UnexpectedPacket(cpid));
    }
    if !data.is_empty() {
        return Err(PacketError::Malformed(
            "configuration acknowledgement must be empty",
        ));
    }
    Ok(())
}

fn send_center(stream: &mut TcpStream, cx: i32, cz: i32) -> Result<(), PacketError> {
    let mut center = Vec::new();
    encode_varint(cx, &mut center);
    encode_varint(cz, &mut center);
    let mut out = Vec::new();
    write_packet(
        &mut out,
        Packet::PlaySetChunkCacheCenter.id(VERSION),
        &center,
    );
    stream.write_all(&out)?;
    Ok(())
}

fn send_unload(stream: &mut TcpStream, (x, z): (i32, i32)) -> Result<(), PacketError> {
    let mut payload = Vec::with_capacity(8);
    payload.extend_from_slice(&z.to_be_bytes());
    payload.extend_from_slice(&x.to_be_bytes());
    let mut out = Vec::new();
    write_packet(&mut out, Packet::PlayForgetLevelChunk.id(VERSION), &payload);
    stream.write_all(&out)?;
    Ok(())
}

fn stream_ready_chunks(
    stream: &mut TcpStream,
    server: &SharedServer,
    center: (i32, i32),
    loaded: &mut BTreeSet<(i32, i32)>,
) -> Result<usize, PacketError> {
    let world = server.world();
    let view = crate::world::chunks_in_view(center.0, center.1, server.view_distance());
    let wanted: BTreeSet<(i32, i32)> = view.iter().copied().collect();
    let stale: Vec<(i32, i32)> = loaded
        .iter()
        .copied()
        .filter(|pos| !wanted.contains(pos))
        .collect();
    for pos in &stale {
        send_unload(stream, *pos)?;
        loaded.remove(pos);
    }
    let missing: Vec<(i32, i32)> = view
        .iter()
        .copied()
        .filter(|pos| !loaded.contains(pos) && world.cached_payload(pos.0, pos.1).is_none())
        .collect();
    world.request_payloads(missing.into_iter().take(VIEW_LOOKAHEAD));
    let batch: Vec<((i32, i32), Vec<u8>)> = view
        .iter()
        .copied()
        .filter(|pos| !loaded.contains(pos))
        .filter_map(|pos| {
            world
                .cached_payload(pos.0, pos.1)
                .map(|payload| (pos, payload))
        })
        .take(CHUNK_BATCH_LIMIT)
        .collect();
    if batch.is_empty() {
        return Ok(0);
    }
    let mut out = Vec::new();
    write_packet(&mut out, Packet::PlayChunkBatchStart.id(VERSION), &[]);
    for (_, payload) in &batch {
        write_packet(
            &mut out,
            Packet::PlayLevelChunkWithLight.id(VERSION),
            payload,
        );
    }
    let mut size = Vec::new();
    encode_varint(batch.len() as i32, &mut size);
    write_packet(&mut out, Packet::PlayChunkBatchFinished.id(VERSION), &size);
    stream.write_all(&out)?;
    for (pos, _) in batch {
        loaded.insert(pos);
    }
    Ok(loaded.len())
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
    let mut view = crate::world::PlayerView::new(spawn_x, spawn_y, spawn_z)
        .with_view_distance(server.view_distance());
    let login = PlayLogin {
        entity_id: PLAYER_ENTITY_ID,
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
        previous_game_mode: 0,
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
    send_join_state(stream, &name, &uuid)?;

    let mut loaded = BTreeSet::new();
    let mut last_center = view.chunk();
    send_center(stream, last_center.0, last_center.1)?;
    stream_ready_chunks(stream, server, view.chunk(), &mut loaded)?;

    stream.set_read_timeout(Some(Duration::from_millis(25)))?;
    let mut last_keepalive = Instant::now();
    let mut keepalive_id = 0i64;
    let mut reader = crate::packet::FrameReader::default();
    loop {
        if server.is_shutting_down() {
            break;
        }
        match reader.read(stream) {
            Ok((pid, data)) => {
                if pid == Packet::PlayAcceptTeleportation.id(VERSION) {
                    let _ = decode_accept_teleportation(&data)?;
                } else if pid == Packet::PlayChunkBatchReceived.id(VERSION) {
                    let _ = decode_chunk_batch_received(&data)?;
                } else if pid == Packet::PlayPingRequest.id(VERSION) {
                    let mut out = Vec::new();
                    write_packet(&mut out, Packet::PlayPongResponse.id(VERSION), &data);
                    stream.write_all(&out)?;
                } else if pid == Packet::PlayKeepAliveServerbound.id(VERSION) {
                    // Client keep-alive echo; no reply needed.
                } else if view.apply_movement(pid, &data) {
                    // Position updated; the next loop streams newly visible chunks.
                }
            }
            Err(PacketError::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
        let center = view.chunk();
        if center != last_center {
            send_center(stream, center.0, center.1)?;
            last_center = center;
        }
        stream_ready_chunks(stream, server, center, &mut loaded)?;
        if last_keepalive.elapsed() >= Duration::from_secs(10) {
            keepalive_id += 1;
            let mut out = Vec::new();
            write_packet(
                &mut out,
                Packet::PlayKeepAliveClientbound.id(VERSION),
                &keepalive_id.to_be_bytes(),
            );
            if stream.write_all(&out).is_err() {
                break;
            }
            last_keepalive = Instant::now();
        }
    }
    Ok(())
}
