//! Protocol 777 (Minecraft 26.3) packet codecs and native captures.
//!
//! The fixtures were captured from a verified vanilla 26.3 server
//! (`scripts/migration-26.3/capture_bootstrap.py`). Every frame ID is validated
//! against the pinned native packet report in [`crate::protocol`].

use std::io::{Cursor, Read};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

use bcore_core::varint::encode_varint;

use crate::item_components::{
    remap_entity_metadata_payload as remap_entity_metadata_payload_26_3, CodecDirection,
    PacketReader,
};
use crate::packet::{read_string, read_varint, write_packet, write_string, PacketError};
use crate::protocol::{Direction, Packet, PacketState, ProtocolVersion};

pub const PROTOCOL_26_3: ProtocolVersion = ProtocolVersion::V26_3;
pub const PROTOCOL_ID_26_3: i32 = 777;
pub const DATA_VERSION_26_3: i32 = 5023;

pub const CONFIG_CAPTURE_SHA256: &str =
    "e580e7f3cc3eaf56137a0a1151f81cd17e8861a840e02517a31150f2587284be";
pub const PLAY_CAPTURE_SHA256: &str =
    "18d1301c4d651dcba26b27402d985ccb681c8177a006b05d5c737829f20af577";
pub const LOGIN_SUCCESS_CAPTURE_SHA256: &str =
    "a76caa49a43b41fcf0a67c1c68d7105c3211e53cb80bc4d91d5fd1f163407fa6";

/// Native 26.3 configuration bootstrap frames (binary capture format).
pub const CONFIG_CAPTURE: &[u8] = include_bytes!("../data/config_packets_26_3.bin");
/// Native 26.3 first-batch play frames (binary capture format).
pub const PLAY_CAPTURE: &[u8] = include_bytes!("../data/play_packets_26_3.bin");
/// Raw payload of the native 26.3 `login_finished` packet.
pub const LOGIN_SUCCESS_CAPTURE: &[u8] = include_bytes!("../data/login_success_26_3.bin");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPack {
    pub namespace: String,
    pub id: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginSuccess {
    pub uuid: [u8; 16],
    pub name: String,
    pub properties: Vec<ProfileProperty>,
    pub session_id: [u8; 16],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayLogin {
    pub entity_id: i32,
    pub hardcore: bool,
    pub dimensions: Vec<String>,
    pub max_players: i32,
    pub chunk_radius: i32,
    pub simulation_distance: i32,
    pub reduced_debug_info: bool,
    pub show_death_screen: bool,
    pub limited_crafting: bool,
    pub dimension_type: i32,
    pub dimension_name: String,
    pub hashed_seed: i64,
    pub game_mode: u8,
    /// Protocol 777 encodes None as 0 and Some(mode) as mode + 1.
    pub previous_game_mode: Option<u8>,
    pub debug_world: bool,
    pub flat_world: bool,
    pub last_death_location: Option<(String, i64)>,
    pub portal_cooldown: i32,
    pub sea_level: i32,
    pub online_mode: bool,
    pub enforces_secure_chat: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerPosition {
    pub teleport_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    pub delta_z: f64,
    pub yaw: f32,
    pub pitch: f32,
    /// `Relative` bit set, encoded as a big-endian 32-bit integer.
    pub relatives: u32,
}

/// 26.3 `accept_teleportation` echoes id plus position and rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AcceptTeleportation {
    pub teleport_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

impl PlayerPosition {
    pub fn accept_teleportation(&self) -> AcceptTeleportation {
        AcceptTeleportation {
            teleport_id: self.teleport_id,
            x: self.x,
            y: self.y,
            z: self.z,
            yaw: self.yaw,
            pitch: self.pitch,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(out, "{byte:02x}").expect("writing to String cannot fail");
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn read_exact<const N: usize>(cur: &mut Cursor<&[u8]>) -> Result<[u8; N], PacketError> {
    let mut out = [0u8; N];
    cur.read_exact(&mut out)?;
    Ok(out)
}

fn read_bool(cur: &mut Cursor<&[u8]>) -> Result<bool, PacketError> {
    match read_exact::<1>(cur)?[0] {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(PacketError::Malformed("invalid boolean")),
    }
}

fn write_bool(value: bool, out: &mut Vec<u8>) {
    out.push(u8::from(value));
}

fn read_u8(cur: &mut Cursor<&[u8]>) -> Result<u8, PacketError> {
    Ok(read_exact::<1>(cur)?[0])
}

fn read_i32(cur: &mut Cursor<&[u8]>) -> Result<i32, PacketError> {
    Ok(i32::from_be_bytes(read_exact::<4>(cur)?))
}

fn read_i64(cur: &mut Cursor<&[u8]>) -> Result<i64, PacketError> {
    Ok(i64::from_be_bytes(read_exact::<8>(cur)?))
}

fn read_f32(cur: &mut Cursor<&[u8]>) -> Result<f32, PacketError> {
    Ok(f32::from_be_bytes(read_exact::<4>(cur)?))
}

fn read_f64(cur: &mut Cursor<&[u8]>) -> Result<f64, PacketError> {
    Ok(f64::from_be_bytes(read_exact::<8>(cur)?))
}

fn ensure_consumed(
    cur: &Cursor<&[u8]>,
    length: usize,
    message: &'static str,
) -> Result<(), PacketError> {
    if cur.position() as usize != length {
        return Err(PacketError::Malformed(message));
    }
    Ok(())
}

/// Decode the `[u32 count][i32 id][u32 len][payload]...` capture format and
/// validate every packet ID against the native 26.3 catalog.
pub fn decode_capture(
    bytes: &[u8],
    state: PacketState,
    direction: Direction,
) -> Result<Vec<(i32, Vec<u8>)>, PacketError> {
    if bytes.len() < 4 {
        return Err(PacketError::Malformed("capture shorter than count header"));
    }
    let count = u32::from_be_bytes(bytes[..4].try_into().expect("checked length")) as usize;
    let body = &bytes[4..];
    let mut cur = Cursor::new(body);
    let catalog = PROTOCOL_26_3.catalog();
    let mut frames = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let header = read_exact::<8>(&mut cur)?;
        let packet_id = i32::from_be_bytes(header[..4].try_into().expect("checked length"));
        let length = u32::from_be_bytes(header[4..].try_into().expect("checked length")) as usize;
        let position = cur.position() as usize;
        let end = position
            .checked_add(length)
            .filter(|end| *end <= body.len())
            .ok_or(PacketError::Malformed("capture frame extends past end"))?;
        if catalog.name(state, direction, packet_id).is_none() {
            return Err(PacketError::Malformed(
                "capture frame uses an ID absent from the 26.3 catalog",
            ));
        }
        frames.push((packet_id, body[position..end].to_vec()));
        cur.set_position(end as u64);
    }
    if cur.position() as usize != body.len() {
        return Err(PacketError::Malformed(
            "trailing bytes after capture frames",
        ));
    }
    Ok(frames)
}

pub fn encode_known_packs_response(packs: &[KnownPack]) -> Vec<u8> {
    let mut out = Vec::new();
    encode_varint(packs.len() as i32, &mut out);
    for pack in packs {
        write_string(&pack.namespace, &mut out);
        write_string(&pack.id, &mut out);
        write_string(&pack.version, &mut out);
    }
    out
}

pub fn decode_known_packs(payload: &[u8]) -> Result<Vec<KnownPack>, PacketError> {
    let mut cur = Cursor::new(payload);
    let count = read_varint(&mut cur)?;
    if !(0..=1024).contains(&count) {
        return Err(PacketError::Malformed("invalid known-packs count"));
    }
    let mut packs = Vec::with_capacity(count as usize);
    for _ in 0..count {
        packs.push(KnownPack {
            namespace: read_string(&mut cur, 32767)?,
            id: read_string(&mut cur, 32767)?,
            version: read_string(&mut cur, 32767)?,
        });
    }
    ensure_consumed(&cur, payload.len(), "trailing known-packs payload")?;
    Ok(packs)
}

/// Native 26.3 configuration frame sequence, validated against the catalog.
pub fn config_frames() -> &'static [(i32, Vec<u8>)] {
    static FRAMES: OnceLock<Vec<(i32, Vec<u8>)>> = OnceLock::new();
    FRAMES
        .get_or_init(|| {
            assert_eq!(
                sha256_hex(CONFIG_CAPTURE),
                CONFIG_CAPTURE_SHA256,
                "26.3 configuration capture changed"
            );
            let frames = decode_capture(
                CONFIG_CAPTURE,
                PacketState::Configuration,
                Direction::Clientbound,
            )
            .expect("native 26.3 configuration capture");
            validate_config_frames(&frames);
            frames
        })
        .as_slice()
}

fn validate_config_frames(frames: &[(i32, Vec<u8>)]) {
    let id = |packet: Packet| packet.id(PROTOCOL_26_3);
    assert_eq!(frames.len(), 37, "native 26.3 configuration frame count");
    assert_eq!(frames[0].0, id(Packet::ConfigCustomPayloadClientbound));
    assert_eq!(frames[1].0, id(Packet::ConfigUpdateEnabledFeatures));
    assert_eq!(frames[2].0, id(Packet::ConfigSelectKnownPacksClientbound));
    assert_eq!(frames[2].0, 15, "26.3 moved select_known_packs to 0x0f");
    let packs = decode_known_packs(&frames[2].1).expect("select_known_packs payload");
    assert_eq!(
        packs,
        vec![KnownPack {
            namespace: "minecraft".to_owned(),
            id: "core".to_owned(),
            version: "26.3".to_owned(),
        }]
    );
    for (frame_id, _) in &frames[3..35] {
        assert_eq!(*frame_id, id(Packet::ConfigRegistryData));
    }
    assert_eq!(frames[35].0, id(Packet::ConfigUpdateTags));
    assert_eq!(
        frames[36].0,
        id(Packet::ConfigFinishConfigurationClientbound)
    );
    assert!(frames[36].1.is_empty());
}

/// Native 26.3 first play batch, validated against the catalog and codecs.
pub fn play_frames() -> &'static [(i32, Vec<u8>)] {
    static FRAMES: OnceLock<Vec<(i32, Vec<u8>)>> = OnceLock::new();
    FRAMES
        .get_or_init(|| {
            assert_eq!(
                sha256_hex(PLAY_CAPTURE),
                PLAY_CAPTURE_SHA256,
                "26.3 play capture changed"
            );
            let frames = decode_capture(PLAY_CAPTURE, PacketState::Play, Direction::Clientbound)
                .expect("native 26.3 play capture");
            validate_play_frames(&frames);
            frames
        })
        .as_slice()
}

fn validate_play_frames(frames: &[(i32, Vec<u8>)]) {
    let id = |packet: Packet| packet.id(PROTOCOL_26_3);
    assert_eq!(frames.len(), 38, "native 26.3 first-batch frame count");
    assert_eq!(frames[0].0, id(Packet::PlayLogin));
    assert_eq!(frames[0].0, 50, "26.3 login is 0x32");
    let login = decode_play_login_payload(&frames[0].1).expect("native 26.3 play login");
    assert_eq!(login.entity_id, 45);
    assert_eq!(
        login.dimensions,
        vec![
            "minecraft:overworld".to_owned(),
            "minecraft:the_end".to_owned(),
            "minecraft:the_nether".to_owned(),
        ]
    );
    assert_eq!(login.max_players, 2);
    assert_eq!(login.chunk_radius, 2);
    assert_eq!(login.simulation_distance, 2);
    assert_eq!(login.dimension_name, "minecraft:overworld");
    assert_eq!(login.hashed_seed, -1328540181389140506);
    assert_eq!(login.sea_level, 63);
    assert!(!login.online_mode);
    assert!(!login.enforces_secure_chat);
    assert_eq!(frames[9].0, id(Packet::PlayPlayerPosition));
    assert_eq!(frames[9].0, 73, "26.3 player_position is 0x49");
    let position = decode_player_position(&frames[9].1).expect("native 26.3 player_position");
    assert_eq!(position.teleport_id, 1);
    assert_eq!(position.relatives, 0);
    let payload = encode_player_position_payload(&position);
    assert_eq!(payload, frames[9].1, "player_position codec parity");
    assert_eq!(frames[27].0, id(Packet::PlayChunkBatchStart));
    let chunks = frames[28..37]
        .iter()
        .filter(|(frame_id, _)| *frame_id == id(Packet::PlayLevelChunkWithLight))
        .count();
    assert_eq!(chunks, 9, "first native 26.3 chunk batch");
    assert_eq!(frames[37].0, id(Packet::PlayChunkBatchFinished));
    let mut cur = Cursor::new(frames[37].1.as_slice());
    assert_eq!(read_varint(&mut cur).expect("batch size"), 9);
    ensure_consumed(&cur, frames[37].1.len(), "batch footer").expect("exact batch size");
}

pub fn encode_handshake_26_3(server_address: &str, server_port: u16, next_state: i32) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(PROTOCOL_ID_26_3, &mut payload);
    write_string(server_address, &mut payload);
    payload.extend_from_slice(&server_port.to_be_bytes());
    encode_varint(next_state, &mut payload);
    let mut frame = Vec::new();
    write_packet(
        &mut frame,
        Packet::HandshakeIntention.id(PROTOCOL_26_3),
        &payload,
    );
    frame
}

pub fn encode_login_hello_26_3(name: &str, uuid: &[u8; 16]) -> Vec<u8> {
    let mut payload = Vec::new();
    write_string(name, &mut payload);
    payload.extend_from_slice(uuid);
    let mut frame = Vec::new();
    write_packet(&mut frame, Packet::LoginHello.id(PROTOCOL_26_3), &payload);
    frame
}

pub fn encode_login_success_payload(login: &LoginSuccess) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&login.uuid);
    write_string(&login.name, &mut payload);
    encode_varint(login.properties.len() as i32, &mut payload);
    for property in &login.properties {
        write_string(&property.name, &mut payload);
        write_string(&property.value, &mut payload);
        match &property.signature {
            Some(signature) => {
                write_bool(true, &mut payload);
                write_string(signature, &mut payload);
            }
            None => write_bool(false, &mut payload),
        }
    }
    payload.extend_from_slice(&login.session_id);
    payload
}

pub fn encode_login_success(login: &LoginSuccess) -> Vec<u8> {
    let mut frame = Vec::new();
    write_packet(
        &mut frame,
        Packet::LoginFinished.id(PROTOCOL_26_3),
        &encode_login_success_payload(login),
    );
    frame
}

pub fn decode_login_success(payload: &[u8]) -> Result<LoginSuccess, PacketError> {
    let mut cur = Cursor::new(payload);
    let uuid = read_exact::<16>(&mut cur)?;
    let name = read_string(&mut cur, 16)?;
    let count = read_varint(&mut cur)?;
    if !(0..=1024).contains(&count) {
        return Err(PacketError::Malformed("invalid profile property count"));
    }
    let mut properties = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let name = read_string(&mut cur, 32767)?;
        let value = read_string(&mut cur, 32767)?;
        let signature = if read_bool(&mut cur)? {
            Some(read_string(&mut cur, 32767)?)
        } else {
            None
        };
        properties.push(ProfileProperty {
            name,
            value,
            signature,
        });
    }
    let session_id = read_exact::<16>(&mut cur)?;
    ensure_consumed(&cur, payload.len(), "trailing login success payload")?;
    Ok(LoginSuccess {
        uuid,
        name,
        properties,
        session_id,
    })
}

pub fn decode_play_login_payload(payload: &[u8]) -> Result<PlayLogin, PacketError> {
    let mut cur = Cursor::new(payload);
    let entity_id = read_i32(&mut cur)?;
    let hardcore = read_bool(&mut cur)?;
    let dimension_count = read_varint(&mut cur)?;
    if !(0..=64).contains(&dimension_count) {
        return Err(PacketError::Malformed("invalid dimension count"));
    }
    let mut dimensions = Vec::with_capacity(dimension_count as usize);
    for _ in 0..dimension_count {
        dimensions.push(read_string(&mut cur, 32767)?);
    }
    let max_players = read_varint(&mut cur)?;
    let chunk_radius = read_varint(&mut cur)?;
    let simulation_distance = read_varint(&mut cur)?;
    let reduced_debug_info = read_bool(&mut cur)?;
    let show_death_screen = read_bool(&mut cur)?;
    let limited_crafting = read_bool(&mut cur)?;
    let dimension_type = read_varint(&mut cur)?;
    let dimension_name = read_string(&mut cur, 32767)?;
    let hashed_seed = read_i64(&mut cur)?;
    let game_mode = read_u8(&mut cur)?;
    let previous_game_mode = read_u8(&mut cur)?.checked_sub(1);
    if game_mode > 3 || previous_game_mode.is_some_and(|mode| mode > 3) {
        return Err(PacketError::Malformed("invalid game mode"));
    }
    let debug_world = read_bool(&mut cur)?;
    let flat_world = read_bool(&mut cur)?;
    let last_death_location = if read_bool(&mut cur)? {
        Some((read_string(&mut cur, 32767)?, read_i64(&mut cur)?))
    } else {
        None
    };
    let portal_cooldown = read_varint(&mut cur)?;
    let sea_level = read_varint(&mut cur)?;
    let online_mode = read_bool(&mut cur)?;
    let enforces_secure_chat = read_bool(&mut cur)?;
    ensure_consumed(&cur, payload.len(), "trailing play login payload")?;
    Ok(PlayLogin {
        entity_id,
        hardcore,
        dimensions,
        max_players,
        chunk_radius,
        simulation_distance,
        reduced_debug_info,
        show_death_screen,
        limited_crafting,
        dimension_type,
        dimension_name,
        hashed_seed,
        game_mode,
        previous_game_mode,
        debug_world,
        flat_world,
        last_death_location,
        portal_cooldown,
        sea_level,
        online_mode,
        enforces_secure_chat,
    })
}

pub fn encode_play_login_payload(login: &PlayLogin) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&login.entity_id.to_be_bytes());
    write_bool(login.hardcore, &mut payload);
    encode_varint(login.dimensions.len() as i32, &mut payload);
    for dimension in &login.dimensions {
        write_string(dimension, &mut payload);
    }
    encode_varint(login.max_players, &mut payload);
    encode_varint(login.chunk_radius, &mut payload);
    encode_varint(login.simulation_distance, &mut payload);
    write_bool(login.reduced_debug_info, &mut payload);
    write_bool(login.show_death_screen, &mut payload);
    write_bool(login.limited_crafting, &mut payload);
    encode_varint(login.dimension_type, &mut payload);
    write_string(&login.dimension_name, &mut payload);
    payload.extend_from_slice(&login.hashed_seed.to_be_bytes());
    payload.push(login.game_mode);
    payload.push(login.previous_game_mode.map_or(0, |mode| mode + 1));
    write_bool(login.debug_world, &mut payload);
    write_bool(login.flat_world, &mut payload);
    match &login.last_death_location {
        Some((dimension, position)) => {
            write_bool(true, &mut payload);
            write_string(dimension, &mut payload);
            payload.extend_from_slice(&position.to_be_bytes());
        }
        None => write_bool(false, &mut payload),
    }
    encode_varint(login.portal_cooldown, &mut payload);
    encode_varint(login.sea_level, &mut payload);
    write_bool(login.online_mode, &mut payload);
    write_bool(login.enforces_secure_chat, &mut payload);
    payload
}

pub fn encode_play_login(login: &PlayLogin) -> Vec<u8> {
    let mut frame = Vec::new();
    write_packet(
        &mut frame,
        Packet::PlayLogin.id(PROTOCOL_26_3),
        &encode_play_login_payload(login),
    );
    frame
}

pub fn encode_player_position_payload(position: &PlayerPosition) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(position.teleport_id, &mut payload);
    payload.extend_from_slice(&position.x.to_be_bytes());
    payload.extend_from_slice(&position.y.to_be_bytes());
    payload.extend_from_slice(&position.z.to_be_bytes());
    payload.extend_from_slice(&position.delta_x.to_be_bytes());
    payload.extend_from_slice(&position.delta_y.to_be_bytes());
    payload.extend_from_slice(&position.delta_z.to_be_bytes());
    payload.extend_from_slice(&position.yaw.to_be_bytes());
    payload.extend_from_slice(&position.pitch.to_be_bytes());
    payload.extend_from_slice(&position.relatives.to_be_bytes());
    payload
}

pub fn encode_player_position(position: &PlayerPosition) -> Vec<u8> {
    let mut frame = Vec::new();
    write_packet(
        &mut frame,
        Packet::PlayPlayerPosition.id(PROTOCOL_26_3),
        &encode_player_position_payload(position),
    );
    frame
}

pub fn decode_player_position(payload: &[u8]) -> Result<PlayerPosition, PacketError> {
    let mut cur = Cursor::new(payload);
    let teleport_id = read_varint(&mut cur)?;
    let x = read_f64(&mut cur)?;
    let y = read_f64(&mut cur)?;
    let z = read_f64(&mut cur)?;
    let delta_x = read_f64(&mut cur)?;
    let delta_y = read_f64(&mut cur)?;
    let delta_z = read_f64(&mut cur)?;
    let yaw = read_f32(&mut cur)?;
    let pitch = read_f32(&mut cur)?;
    let relatives = u32::from_be_bytes(read_exact::<4>(&mut cur)?);
    ensure_consumed(&cur, payload.len(), "trailing player position payload")?;
    Ok(PlayerPosition {
        teleport_id,
        x,
        y,
        z,
        delta_x,
        delta_y,
        delta_z,
        yaw,
        pitch,
        relatives,
    })
}

pub fn encode_accept_teleportation_payload(value: &AcceptTeleportation) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(value.teleport_id, &mut payload);
    payload.extend_from_slice(&value.x.to_be_bytes());
    payload.extend_from_slice(&value.y.to_be_bytes());
    payload.extend_from_slice(&value.z.to_be_bytes());
    payload.extend_from_slice(&value.yaw.to_be_bytes());
    payload.extend_from_slice(&value.pitch.to_be_bytes());
    payload
}

pub fn encode_accept_teleportation(value: &AcceptTeleportation) -> Vec<u8> {
    let mut frame = Vec::new();
    write_packet(
        &mut frame,
        Packet::PlayAcceptTeleportation.id(PROTOCOL_26_3),
        &encode_accept_teleportation_payload(value),
    );
    frame
}

pub fn decode_accept_teleportation(payload: &[u8]) -> Result<AcceptTeleportation, PacketError> {
    let mut cur = Cursor::new(payload);
    let teleport_id = read_varint(&mut cur)?;
    let x = read_f64(&mut cur)?;
    let y = read_f64(&mut cur)?;
    let z = read_f64(&mut cur)?;
    let yaw = read_f32(&mut cur)?;
    let pitch = read_f32(&mut cur)?;
    ensure_consumed(&cur, payload.len(), "trailing accept_teleportation payload")?;
    if !crate::world::valid_position([x, y, z]) || !yaw.is_finite() || !pitch.is_finite() {
        return Err(PacketError::Malformed("invalid teleport confirmation"));
    }
    Ok(AcceptTeleportation {
        teleport_id,
        x,
        y,
        z,
        yaw,
        pitch,
    })
}

pub fn encode_chunk_batch_received(desired_chunks_per_tick: f32) -> Vec<u8> {
    let mut frame = Vec::new();
    write_packet(
        &mut frame,
        Packet::PlayChunkBatchReceived.id(PROTOCOL_26_3),
        &desired_chunks_per_tick.to_be_bytes(),
    );
    frame
}

pub fn decode_chunk_batch_received(payload: &[u8]) -> Result<f32, PacketError> {
    let mut cur = Cursor::new(payload);
    let desired = read_f32(&mut cur)?;
    ensure_consumed(&cur, payload.len(), "trailing chunk_batch_received payload")?;
    Ok(desired)
}

pub fn encode_chunk_batch_finished(batch_size: i32) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(batch_size, &mut payload);
    let mut frame = Vec::new();
    write_packet(
        &mut frame,
        Packet::PlayChunkBatchFinished.id(PROTOCOL_26_3),
        &payload,
    );
    frame
}

fn packet_for_id(version: ProtocolVersion, direction: Direction, id: i32) -> Option<Packet> {
    Packet::ALL.iter().copied().find(|packet| {
        packet.state() == PacketState::Play
            && packet.direction() == direction
            && packet.optional_id(version) == Some(id)
    })
}

fn map_play_id(
    from: ProtocolVersion,
    to: ProtocolVersion,
    direction: Direction,
    id: i32,
) -> Option<(Option<Packet>, i32)> {
    let packet = packet_for_id(from, direction, id);
    let target = packet
        .and_then(|packet| packet.optional_id(to))
        .or_else(|| {
            let name = from.catalog().name(PacketState::Play, direction, id)?;
            to.catalog().id(PacketState::Play, direction, name)
        })?;
    Some((packet, target))
}

fn remap_block_update_payload_26_3(payload: &[u8]) -> Option<Vec<u8>> {
    if payload.len() < 9 {
        return None;
    }
    let mut cur = Cursor::new(payload);
    let mut position = [0u8; 8];
    cur.read_exact(&mut position).ok()?;
    let state = read_varint(&mut cur).ok()?;
    if state < 0 || cur.position() as usize != payload.len() {
        return None;
    }
    let mapped = bcore_registry::remap_worldgen_state_to_26_3(state as u32)?;
    let mut out = Vec::with_capacity(payload.len());
    out.extend_from_slice(&position);
    encode_varint(mapped as i32, &mut out);
    Some(out)
}

fn remap_block_event(payload: &[u8]) -> Option<Vec<u8>> {
    // Packed position, event and parameter precede a BLOCK registry ID.
    let mut out = payload.get(..10)?.to_vec();
    let mut input = Cursor::new(&payload[10..]);
    let id = u32::try_from(read_varint(&mut input).ok()?).ok()?;
    if input.position() as usize != input.get_ref().len() {
        return None;
    }
    let mapped = bcore_registry::remap_registry_id_26_2_to_26_3("BLOCK", id)?;
    encode_varint(mapped as i32, &mut out);
    Some(out)
}

fn remap_level_event(payload: &[u8]) -> Option<Vec<u8>> {
    if payload.len() != 17 || payload[16] > 1 {
        return None;
    }
    let mut out = payload.to_vec();
    // Destroy-block data is a fixed-width state ID. Mining progress carries
    // a face ordinal in the same field and must stay unchanged.
    if payload[..4] == 2001i32.to_be_bytes() {
        let state = u32::from_be_bytes(payload[12..16].try_into().ok()?);
        let wire = bcore_registry::remap_worldgen_state_to_26_3(state)?;
        out[12..16].copy_from_slice(&wire.to_be_bytes());
    }
    Some(out)
}

/// The shared update encoder writes four long arrays. Protocol 777 encodes
/// each BitSet as the minimal byte array, least significant byte first.
fn remap_light_update(payload: &[u8]) -> Option<Vec<u8>> {
    let mut input = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len());
    for _ in 0..2 {
        encode_varint(read_varint(&mut input).ok()?, &mut out); // signed chunk X/Z
    }
    let mut masks = [0u64; 4];
    for mask in &mut masks {
        *mask = match read_varint(&mut input).ok()? {
            0 => 0,
            1 => u64::from_be_bytes(read_exact(&mut input).ok()?),
            _ => return None,
        };
        if *mask >> crate::chunk::LIGHT_SECTION_COUNT != 0 {
            return None;
        }
        let size = (64 - mask.leading_zeros()).div_ceil(8) as usize;
        encode_varint(size as i32, &mut out);
        out.extend_from_slice(&mask.to_le_bytes()[..size]);
    }
    let arrays = input.position() as usize;
    for i in 0..2 {
        if masks[i] & masks[i + 2] != 0
            || read_varint(&mut input).ok()? != masks[i].count_ones() as i32
        {
            return None;
        }
        for _ in 0..masks[i].count_ones() {
            if read_varint(&mut input).ok()? != 2048 {
                return None;
            }
            let end = input.position() + 2048;
            if end > payload.len() as u64 {
                return None;
            }
            input.set_position(end);
        }
    }
    if input.position() != payload.len() as u64 {
        return None;
    }
    out.extend_from_slice(&payload[arrays..]);
    Some(out)
}

fn remap_respawn(payload: &[u8]) -> Option<Vec<u8>> {
    let mut input = Cursor::new(payload);
    read_varint(&mut input).ok()?; // dimension type
    read_string(&mut input, 32767).ok()?;
    read_i64(&mut input).ok()?; // seed hash
    if read_u8(&mut input).ok()? > 3 {
        return None;
    }
    let index = input.position() as usize;
    let previous = match read_u8(&mut input).ok()? {
        0xff => 0,
        mode @ 0..=3 => mode + 1,
        _ => return None,
    };
    read_bool(&mut input).ok()?; // debug
    read_bool(&mut input).ok()?; // flat
    if read_bool(&mut input).ok()? {
        read_string(&mut input, 32767).ok()?;
        read_i64(&mut input).ok()?;
    }
    read_varint(&mut input).ok()?; // portal cooldown
    read_varint(&mut input).ok()?; // sea level
    read_u8(&mut input).ok()?; // keep flags
    if input.position() as usize != payload.len() {
        return None;
    }
    let mut out = payload.to_vec();
    out[index] = previous;
    Some(out)
}

fn remap_spawn_entity_payload(payload: &[u8], remap: fn(u32) -> Option<u32>) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let id = read_varint(&mut cur).ok()?;
    if id < 0 {
        return None;
    }
    let mut uuid = [0u8; 16];
    cur.read_exact(&mut uuid).ok()?;
    let entity_type = read_varint(&mut cur).ok()?;
    if entity_type < 0 {
        return None;
    }
    let mapped = remap(entity_type as u32)?;
    let mut out = Vec::with_capacity(payload.len());
    encode_varint(id, &mut out);
    out.extend_from_slice(&uuid);
    encode_varint(mapped as i32, &mut out);
    out.extend_from_slice(&payload[cur.position() as usize..]);
    Some(out)
}

fn remap_set_player_inventory_payload(
    payload: &[u8],
    direction: CodecDirection,
) -> Option<Vec<u8>> {
    let mut reader = PacketReader::new(payload);
    let mut out = Vec::with_capacity(payload.len());
    reader.copy_varint(&mut out)?;
    reader.copy_item_stack(&mut out, direction)?;
    if reader.remaining() != 0 {
        return None;
    }
    Some(out)
}

fn remap_creative_slot_payload(payload: &[u8], direction: CodecDirection) -> Option<Vec<u8>> {
    if payload.len() < 2 {
        return None;
    }
    let mut reader = PacketReader::new(payload);
    let mut out = Vec::with_capacity(payload.len());
    reader.copy_bytes(&mut out, 2)?;
    reader.copy_item_stack(&mut out, direction)?;
    if reader.remaining() != 0 {
        return None;
    }
    Some(out)
}

fn remap_equipment_payload(payload: &[u8], direction: CodecDirection) -> Option<Vec<u8>> {
    let mut reader = PacketReader::new(payload);
    let mut out = Vec::new();
    let id = reader.read_varint()?;
    if id < 0 {
        return None;
    }
    encode_varint(id, &mut out);
    loop {
        let slot = reader.read_u8()?;
        out.push(slot);
        reader.copy_item_stack(&mut out, direction)?;
        if slot & 0x80 == 0 {
            break;
        }
    }
    if reader.remaining() != 0 {
        return None;
    }
    Some(out)
}

fn remap_container_set_slot_payload(payload: &[u8], direction: CodecDirection) -> Option<Vec<u8>> {
    let mut reader = PacketReader::new(payload);
    let mut out = Vec::with_capacity(payload.len());
    reader.copy_varint(&mut out)?; // window id
    reader.copy_varint(&mut out)?; // state id
    reader.copy_bytes(&mut out, 2)?; // slot i16
    reader.copy_item_stack(&mut out, direction)?;
    if reader.remaining() != 0 {
        return None;
    }
    Some(out)
}

fn remap_container_set_content_payload(
    payload: &[u8],
    direction: CodecDirection,
) -> Option<Vec<u8>> {
    let mut reader = PacketReader::new(payload);
    let mut out = Vec::with_capacity(payload.len());
    reader.copy_varint(&mut out)?; // window id
    reader.copy_varint(&mut out)?; // state id
    let count = reader.read_varint()?;
    if !(0..=4096).contains(&count) {
        return None;
    }
    encode_varint(count, &mut out);
    for _ in 0..count {
        reader.copy_item_stack(&mut out, direction)?;
    }
    reader.copy_item_stack(&mut out, direction)?; // carried
    if reader.remaining() != 0 {
        return None;
    }
    Some(out)
}

fn remap_cursor_item_payload(payload: &[u8], direction: CodecDirection) -> Option<Vec<u8>> {
    let mut reader = PacketReader::new(payload);
    let mut out = Vec::with_capacity(payload.len());
    reader.copy_item_stack(&mut out, direction)?;
    if reader.remaining() != 0 {
        return None;
    }
    Some(out)
}

fn remap_entity_metadata_payload_direction(
    payload: &[u8],
    direction: CodecDirection,
) -> Option<Vec<u8>> {
    remap_entity_metadata_payload_26_3(payload, direction)
}

/// Translate one outbound play packet encoded with 26.2 IDs/payloads into its
/// 26.3 form. Block state IDs, entity types, item stacks (including nested
/// component patches), and entity metadata values are remapped through the
/// authenticated 26.2/26.3 tables.
pub fn translate_outbound_play_packet_26_2_to_26_3(
    id_26_2: i32,
    payload: &[u8],
) -> Option<(i32, Vec<u8>)> {
    let (packet, target) = map_play_id(
        ProtocolVersion::V26_2,
        PROTOCOL_26_3,
        Direction::Clientbound,
        id_26_2,
    )?;
    let payload = match packet {
        Some(Packet::PlayBlockUpdate) => remap_block_update_payload_26_3(payload)?,
        Some(Packet::PlayBlockEvent) => remap_block_event(payload)?,
        Some(Packet::PlayLevelEvent) => remap_level_event(payload)?,
        Some(Packet::PlaySound) => crate::item_components::sound_packet_26_3(payload)?,
        Some(Packet::PlayLightUpdate) => remap_light_update(payload)?,
        Some(Packet::PlayLevelParticles) => crate::item_components::level_particles_26_3(payload)?,
        Some(Packet::PlayRespawn) => remap_respawn(payload)?,
        Some(Packet::PlayAddEntity) => {
            remap_spawn_entity_payload(payload, bcore_registry::remap_entity_type_26_2_to_26_3)?
        }
        Some(Packet::PlaySetPlayerInventory) => {
            remap_set_player_inventory_payload(payload, CodecDirection::To26_3)?
        }
        Some(Packet::PlaySetEquipment) => remap_equipment_payload(payload, CodecDirection::To26_3)?,
        Some(Packet::PlaySetEntityData) => {
            remap_entity_metadata_payload_direction(payload, CodecDirection::To26_3)?
        }
        Some(Packet::PlayContainerSetSlot) => {
            remap_container_set_slot_payload(payload, CodecDirection::To26_3)?
        }
        Some(Packet::PlayContainerSetContent) => {
            remap_container_set_content_payload(payload, CodecDirection::To26_3)?
        }
        Some(Packet::PlaySetCursorItem) => {
            remap_cursor_item_payload(payload, CodecDirection::To26_3)?
        }
        _ => payload.to_vec(),
    };
    Some((target, payload))
}

/// Translate a 26.3 frame with a 26.2 equivalent. The live reader preserves
/// the additional teleport coordinates and the new mining direction separately.
pub fn translate_inbound_play_packet_26_3_to_26_2(
    id_26_3: i32,
    payload: &[u8],
) -> Option<(i32, Vec<u8>)> {
    let (packet, target) = map_play_id(
        PROTOCOL_26_3,
        ProtocolVersion::V26_2,
        Direction::Serverbound,
        id_26_3,
    )?;
    let payload = match packet {
        Some(Packet::PlayAcceptTeleportation) => {
            let accept = decode_accept_teleportation(payload).ok()?;
            let mut out = Vec::new();
            encode_varint(accept.teleport_id, &mut out);
            out
        }
        Some(Packet::PlaySetCreativeModeSlot) => {
            remap_creative_slot_payload(payload, CodecDirection::To26_2)?
        }
        Some(Packet::PlayContainerClick) => crate::blocks::packets::remap_click_26_3(payload)?,
        Some(Packet::PlayPlayerAction) => {
            crate::blocks::packets::remap_player_action_26_3(payload)?
        }
        _ => payload.to_vec(),
    };
    Some((target, payload))
}

#[cfg(test)]
pub(crate) mod gameplay_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::read_frame;

    #[test]
    fn native_26_3_shared_wire_packets_keep_26_2_payload_layouts() {
        use crate::gameplay::{
            encode_abilities_for, encode_full_health, encode_game_state_change, encode_update_time,
            ClockUpdate, GameMode,
        };
        let frames = play_frames();
        let payload = |packet: Packet| {
            frames
                .iter()
                .find(|(id, _)| *id == packet.id(PROTOCOL_26_3))
                .map(|(_, payload)| payload.clone())
                .unwrap_or_else(|| panic!("missing native {packet:?}"))
        };
        let encoded = |frame: Vec<u8>| {
            let (id, data) = read_frame(&mut Cursor::new(frame)).expect("frame");
            (id, data)
        };
        let (id, body) = encoded(encode_abilities_for(GameMode::Survival));
        assert_eq!(id, Packet::PlayPlayerAbilities.id(ProtocolVersion::V26_2));
        assert_eq!(body, payload(Packet::PlayPlayerAbilities));
        let (_, body) = encoded(encode_full_health());
        assert_eq!(body, payload(Packet::PlaySetHealth));
        let (_, body) = encoded(encode_game_state_change(13, 0.0));
        assert_eq!(body, payload(Packet::PlayGameEvent));
        let (_, body) = encoded(encode_update_time(
            108,
            &[ClockUpdate::running(1, 108), ClockUpdate::running(0, 108)],
        ));
        assert_eq!(body, payload(Packet::PlaySetTime));
    }

    #[test]
    fn native_capture_hashes_and_catalog_checks_pass() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../data/protocol_26_3.json")).unwrap();
        for (file, capture) in [
            ("config_packets_26_3.bin", CONFIG_CAPTURE),
            ("play_packets_26_3.bin", PLAY_CAPTURE),
            ("login_success_26_3.bin", LOGIN_SUCCESS_CAPTURE),
        ] {
            assert_eq!(manifest["files"][file]["bytes"], capture.len());
            assert_eq!(manifest["files"][file]["sha256"], sha256_hex(capture));
        }
        assert_eq!(sha256_hex(CONFIG_CAPTURE), CONFIG_CAPTURE_SHA256);
        assert_eq!(sha256_hex(PLAY_CAPTURE), PLAY_CAPTURE_SHA256);
        assert_eq!(
            sha256_hex(LOGIN_SUCCESS_CAPTURE),
            LOGIN_SUCCESS_CAPTURE_SHA256
        );
        assert_eq!(config_frames().len(), 37);
        assert_eq!(play_frames().len(), 38);
    }

    #[test]
    fn login_success_codec_round_trips_the_native_packet() {
        let decoded = decode_login_success(LOGIN_SUCCESS_CAPTURE).expect("native login success");
        assert_eq!(
            decoded.uuid,
            [
                0x66, 0x20, 0xba, 0xc4, 0x75, 0xa5, 0x3e, 0xaa, 0x8f, 0x10, 0x87, 0x8d, 0xa7, 0xa9,
                0x41, 0xf7
            ]
        );
        assert_eq!(decoded.name, "BCoreProbe");
        assert!(decoded.properties.is_empty());
        assert_ne!(decoded.session_id, [0; 16]);
        assert_eq!(
            encode_login_success_payload(&decoded),
            LOGIN_SUCCESS_CAPTURE
        );

        let mut frame = encode_login_success(&decoded);
        let (id, payload) = read_frame(&mut Cursor::new(frame.clone())).expect("login frame");
        assert_eq!(id, Packet::LoginFinished.id(PROTOCOL_26_3));
        assert_eq!(payload, LOGIN_SUCCESS_CAPTURE);
        frame.clear();
        let mut with_property = decoded;
        with_property.properties.push(ProfileProperty {
            name: "textures".to_owned(),
            value: "abc".to_owned(),
            signature: Some("sig".to_owned()),
        });
        let round = encode_login_success(&with_property);
        let (id, payload) = read_frame(&mut Cursor::new(round)).expect("property frame");
        assert_eq!(id, 2);
        assert_eq!(decode_login_success(&payload).unwrap(), with_property);
    }

    #[test]
    fn play_login_matches_native_fields_and_reencodes_byte_for_byte() {
        let frames = play_frames();
        let login = decode_play_login_payload(&frames[0].1).expect("native login");
        let reencoded = encode_play_login_payload(&login);
        assert_eq!(reencoded, frames[0].1);
        let frame = encode_play_login(&login);
        let (id, payload) = read_frame(&mut Cursor::new(frame)).expect("login frame");
        assert_eq!(id, 50);
        assert_eq!(payload, frames[0].1);
        assert_eq!(decode_play_login_payload(&frames[0].1).unwrap(), login);
    }

    #[test]
    fn player_position_codec_matches_native_packet_and_round_trips() {
        let native = play_frames()[9].1.as_slice();
        assert_eq!(native.len(), 61, "26.3 player_position wire size");
        let position = decode_player_position(native).expect("native position");
        assert_eq!(position.teleport_id, 1);
        assert_eq!((position.x, position.y, position.z), (-9.5, 132.0, 14.5));
        assert_eq!(
            (position.delta_x, position.delta_y, position.delta_z),
            (0.0, 0.0, 0.0)
        );
        assert_eq!((position.yaw, position.pitch), (0.0, 0.0));
        assert_eq!(encode_player_position_payload(&position), native);
        let frame = encode_player_position(&position);
        let (id, payload) = read_frame(&mut Cursor::new(frame)).expect("position frame");
        assert_eq!(id, 73);
        assert_eq!(payload, native);
    }

    #[test]
    fn accept_teleportation_uses_the_26_3_six_field_schema() {
        let position = decode_player_position(&play_frames()[9].1).expect("position");
        let accept = position.accept_teleportation();
        let payload = encode_accept_teleportation_payload(&accept);
        assert_eq!(payload.len(), 33, "varint id + 3 doubles + 2 floats");
        assert_eq!(decode_accept_teleportation(&payload).unwrap(), accept);
        let frame = encode_accept_teleportation(&accept);
        let (id, decoded_payload) = read_frame(&mut Cursor::new(frame)).expect("accept frame");
        assert_eq!(id, 0);
        assert_eq!(decoded_payload, payload);
        // The legacy 26.2 form carried only the teleport id and must fail closed.
        assert!(decode_accept_teleportation(&[0x01]).is_err());
    }

    #[test]
    fn shared_play_translation_maps_ids_and_schema_edge_cases() {
        let chunk = &play_frames()[28].1;
        let (id, payload) = translate_outbound_play_packet_26_2_to_26_3(45, chunk).unwrap();
        assert_eq!(id, 46);
        assert_eq!(payload, *chunk);
        for (old_id, new_id) in [
            (121, 124),
            (65, 66),
            (33, 33),
            (104, 106),
            (113, 115),
            (64, 65),
            (70, 71),
            (16, 16),
            (125, 128),
        ] {
            let (id, payload) =
                translate_outbound_play_packet_26_2_to_26_3(old_id, &[0xaa]).unwrap();
            assert_eq!(id, new_id, "26.2 packet {old_id}");
            assert_eq!(payload, vec![0xaa]);
        }
        assert_eq!(translate_outbound_play_packet_26_2_to_26_3(9999, &[]), None);

        let state = bcore_registry::block_state::STONE;
        let mut block_update = vec![0u8; 8];
        encode_varint(state as i32, &mut block_update);
        let (id, remapped) = translate_outbound_play_packet_26_2_to_26_3(8, &block_update).unwrap();
        assert_eq!(id, 8);
        let mapped = bcore_registry::remap_block_state_26_2_to_26_3(state).unwrap();
        let mut expected = vec![0u8; 8];
        encode_varint(mapped as i32, &mut expected);
        assert_eq!(remapped, expected);

        let position = decode_player_position(&play_frames()[9].1).unwrap();
        let accept = encode_accept_teleportation_payload(&position.accept_teleportation());
        let (id, legacy) = translate_inbound_play_packet_26_3_to_26_2(0, &accept).unwrap();
        assert_eq!(id, 0);
        let mut cur = Cursor::new(legacy.as_slice());
        assert_eq!(read_varint(&mut cur).unwrap(), 1);
        assert_eq!(cur.position() as usize, legacy.len());

        let (id, payload) = translate_inbound_play_packet_26_3_to_26_2(30, &[1, 2, 3]).unwrap();
        assert_eq!(id, 30);
        assert_eq!(payload, vec![1, 2, 3]);
        assert_eq!(translate_inbound_play_packet_26_3_to_26_2(9999, &[]), None);

        let item_old = bcore_registry::registry_id("ITEM", "minecraft:diamond_block").unwrap();
        let item_new = bcore_registry::remap_item_26_2_to_26_3(item_old).unwrap();
        assert_ne!(item_old, item_new);
        let mut inventory = Vec::new();
        encode_varint(5, &mut inventory);
        encode_varint(1, &mut inventory);
        encode_varint(item_old as i32, &mut inventory);
        encode_varint(0, &mut inventory);
        encode_varint(0, &mut inventory);
        let (id, inventory) = translate_outbound_play_packet_26_2_to_26_3(108, &inventory).unwrap();
        assert_eq!(id, 110);
        let mut cur = Cursor::new(inventory.as_slice());
        assert_eq!(read_varint(&mut cur).unwrap(), 5);
        assert_eq!(read_varint(&mut cur).unwrap(), 1);
        assert_eq!(read_varint(&mut cur).unwrap(), item_new as i32);
        assert_eq!(read_varint(&mut cur).unwrap(), 0);
        assert_eq!(read_varint(&mut cur).unwrap(), 0);
        assert_eq!(cur.position() as usize, inventory.len());

        let mut creative = 36i16.to_be_bytes().to_vec();
        encode_varint(1, &mut creative);
        encode_varint(item_new as i32, &mut creative);
        encode_varint(0, &mut creative);
        encode_varint(0, &mut creative);
        let (id, creative) = translate_inbound_play_packet_26_3_to_26_2(57, &creative).unwrap();
        assert_eq!(id, 56);
        let mut cur = Cursor::new(creative.as_slice());
        let mut slot = [0u8; 2];
        cur.read_exact(&mut slot).unwrap();
        assert_eq!(i16::from_be_bytes(slot), 36);
        assert_eq!(read_varint(&mut cur).unwrap(), 1);
        assert_eq!(read_varint(&mut cur).unwrap(), item_old as i32);
        assert_eq!(read_varint(&mut cur).unwrap(), 0);
        assert_eq!(read_varint(&mut cur).unwrap(), 0);
        assert_eq!(cur.position() as usize, creative.len());

        let cow_old = bcore_registry::registry_id("ENTITY_TYPE", "minecraft:cow").unwrap();
        let cow_new = bcore_registry::remap_entity_type_26_2_to_26_3(cow_old).unwrap();
        let mut spawn = Vec::new();
        encode_varint(7, &mut spawn);
        spawn.extend_from_slice(&[3u8; 16]);
        encode_varint(cow_old as i32, &mut spawn);
        spawn.extend_from_slice(&[9, 8, 7]);
        let (id, spawn) = translate_outbound_play_packet_26_2_to_26_3(1, &spawn).unwrap();
        assert_eq!(id, 1);
        let mut cur = Cursor::new(spawn.as_slice());
        assert_eq!(read_varint(&mut cur).unwrap(), 7);
        let mut uuid = [0u8; 16];
        cur.read_exact(&mut uuid).unwrap();
        assert_eq!(uuid, [3u8; 16]);
        assert_eq!(read_varint(&mut cur).unwrap(), cow_new as i32);
        assert_eq!(&spawn[cur.position() as usize..], &[9, 8, 7]);

        let mut equipment = Vec::new();
        encode_varint(7, &mut equipment);
        equipment.push(0);
        encode_varint(1, &mut equipment);
        encode_varint(item_old as i32, &mut equipment);
        encode_varint(0, &mut equipment);
        encode_varint(0, &mut equipment);
        let (id, equipment) = translate_outbound_play_packet_26_2_to_26_3(102, &equipment).unwrap();
        assert_eq!(id, 104);
        let mut cur = Cursor::new(equipment.as_slice());
        assert_eq!(read_varint(&mut cur).unwrap(), 7);
        assert_eq!(cur.get_ref()[cur.position() as usize], 0);
        cur.set_position(cur.position() + 1);
        assert_eq!(read_varint(&mut cur).unwrap(), 1);
        assert_eq!(read_varint(&mut cur).unwrap(), item_new as i32);
    }

    #[test]
    fn container_content_consumes_exactly_the_slots_and_cursor() {
        let translate = |data: &[u8]| translate_outbound_play_packet_26_2_to_26_3(18, data);
        for count in [0, 1, 46, 128, 4096] {
            let mut data = vec![0, 0x80, 1];
            encode_varint(count, &mut data);
            data.resize(data.len() + count as usize + 1, 0);
            assert_eq!(translate(&data), Some((18, data.clone())));
            assert_eq!(translate(&data[..data.len() - 1]), None);
            data.push(0);
            assert_eq!(translate(&data), None);
        }
        for count in [-1, 4097] {
            let mut data = vec![0, 0];
            encode_varint(count, &mut data);
            data.resize(data.len() + count.max(0) as usize + 1, 0);
            assert_eq!(translate(&data), None);
        }
    }

    #[test]
    fn native_26_3_item_component_and_entity_metadata_payloads_translate_byte_for_byte() {
        fn bytes(text: &str) -> Vec<u8> {
            assert_eq!(text.len() % 2, 0);
            (0..text.len())
                .step_by(2)
                .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
                .collect()
        }
        fn stack_tail(payload: &[u8], slot_bytes: usize) -> Option<Vec<u8>> {
            let mut cur = Cursor::new(payload);
            // container_set_slot: window varint, state varint, slot i16
            read_varint(&mut cur).ok()?;
            read_varint(&mut cur).ok()?;
            let mut slot = [0u8; 2];
            cur.read_exact(&mut slot).ok()?;
            assert_eq!(slot_bytes, 2);
            Some(payload[cur.position() as usize..].to_vec())
        }
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../data/item_entity_codecs_26_3.json"))
                .expect("native item/entity codec fixture");
        assert_eq!(fixture["schema"], "bcore.item-entity-codec-captures.v1");
        assert_eq!(fixture["protocol"], PROTOCOL_ID_26_3);
        assert_eq!(
            fixture["jar_sha256"],
            bcore_registry::SERVER_JAR_SHA256_26_3
        );
        let items = fixture["item_samples"].as_array().expect("item samples");
        assert_eq!(items.len(), 38);
        for sample in items {
            let name = sample["name"].as_str().unwrap();
            let old_id = sample["packet_id_26_2"].as_i64().unwrap() as i32;
            let new_id = sample["packet_id_26_3"].as_i64().unwrap() as i32;
            let old_payload = bytes(sample["payload_26_2"].as_str().unwrap());
            let expected = bytes(sample["payload_26_3"].as_str().unwrap());
            let (id, translated) =
                translate_outbound_play_packet_26_2_to_26_3(old_id, &old_payload)
                    .unwrap_or_else(|| panic!("translate item sample {name}"));
            assert_eq!(id, new_id, "item sample {name}");
            assert_eq!(translated, expected, "item sample {name}");

            // Also verify the reverse creative-slot path over the same stack.
            let old_stack = stack_tail(&old_payload, 2).unwrap();
            let new_stack = stack_tail(&expected, 2).unwrap();
            // Two slots (occupied, empty) and a non-empty cursor, multibyte state ID.
            let content = |stack: &[u8]| [&[1, 0x80, 1, 2][..], stack, &[0], stack].concat();
            assert_eq!(
                translate_outbound_play_packet_26_2_to_26_3(18, &content(&old_stack)),
                Some((18, content(&new_stack))),
                "container sample {name}"
            );
            let mut creative_new = 36i16.to_be_bytes().to_vec();
            creative_new.extend_from_slice(&new_stack);
            let (creative_id, creative_old) =
                translate_inbound_play_packet_26_3_to_26_2(57, &creative_new)
                    .unwrap_or_else(|| panic!("translate reverse item sample {name}"));
            assert_eq!(creative_id, 56);
            let mut expected_creative = 36i16.to_be_bytes().to_vec();
            expected_creative.extend_from_slice(&old_stack);
            assert_eq!(
                creative_old, expected_creative,
                "reverse item sample {name}"
            );
        }

        let metadata = fixture["entity_metadata_samples"]
            .as_array()
            .expect("metadata samples");
        assert_eq!(metadata.len(), 7);
        for sample in metadata {
            let name = sample["name"].as_str().unwrap();
            let old_id = sample["packet_id_26_2"].as_i64().unwrap() as i32;
            let new_id = sample["packet_id_26_3"].as_i64().unwrap() as i32;
            let old_payload = bytes(sample["payload_26_2"].as_str().unwrap());
            let expected = bytes(sample["payload_26_3"].as_str().unwrap());
            let (id, translated) =
                translate_outbound_play_packet_26_2_to_26_3(old_id, &old_payload)
                    .unwrap_or_else(|| panic!("translate metadata sample {name}"));
            assert_eq!(id, new_id, "metadata sample {name}");
            assert_eq!(translated, expected, "metadata sample {name}");
        }
    }

    #[test]
    fn item_block_predicates_and_metadata_block_states_remap_versioned_ids() {
        let mut predicate_value = Vec::new();
        encode_varint(1, &mut predicate_value); // one block predicate
        predicate_value.push(1); // blocks present
        encode_varint(2, &mut predicate_value); // HolderSet: one direct block
        let chest_26_2 = bcore_registry::registry_id("BLOCK", "minecraft:chest").unwrap();
        encode_varint(chest_26_2 as i32, &mut predicate_value);
        predicate_value.extend_from_slice(&[0, 0, 0, 0]); // no state/nbt/matchers
        let mut stack = Vec::new();
        encode_varint(1, &mut stack);
        let diamond_26_2 = bcore_registry::registry_id("ITEM", "minecraft:diamond").unwrap();
        encode_varint(diamond_26_2 as i32, &mut stack);
        encode_varint(1, &mut stack);
        encode_varint(0, &mut stack);
        encode_varint(14, &mut stack); // can_place_on (unchanged id, shifted block inside)
        stack.extend_from_slice(&predicate_value);
        let mut inventory = Vec::new();
        encode_varint(5, &mut inventory);
        inventory.extend_from_slice(&stack);
        let (_, translated) = translate_outbound_play_packet_26_2_to_26_3(108, &inventory).unwrap();
        let chest_26_3 = bcore_registry::registry_id_26_3("BLOCK", "minecraft:chest").unwrap();
        assert_ne!(chest_26_2, chest_26_3);
        let mut expected_predicate = Vec::new();
        encode_varint(1, &mut expected_predicate);
        expected_predicate.push(1);
        encode_varint(2, &mut expected_predicate);
        encode_varint(chest_26_3 as i32, &mut expected_predicate);
        expected_predicate.extend_from_slice(&[0, 0, 0, 0]);
        let mut expected = Vec::new();
        encode_varint(5, &mut expected);
        encode_varint(1, &mut expected);
        encode_varint(
            bcore_registry::remap_item_26_2_to_26_3(diamond_26_2).unwrap() as i32,
            &mut expected,
        );
        encode_varint(1, &mut expected);
        encode_varint(0, &mut expected);
        encode_varint(14, &mut expected);
        expected.extend_from_slice(&expected_predicate);
        assert_eq!(translated, expected);

        let state_26_2 = bcore_registry::block_state::CHEST;
        let mut metadata = vec![7u8]; // entity id
        metadata.extend_from_slice(&[8, 14]); // index 8, BLOCK_STATE serializer
        encode_varint(state_26_2 as i32, &mut metadata);
        metadata.push(0xff);
        let (id, translated) = translate_outbound_play_packet_26_2_to_26_3(99, &metadata).unwrap();
        assert_eq!(id, 101);
        let mut expected = vec![7u8, 8, 14];
        encode_varint(
            bcore_registry::remap_block_state_26_2_to_26_3(state_26_2).unwrap() as i32,
            &mut expected,
        );
        expected.push(0xff);
        assert_eq!(translated, expected);
    }

    #[test]
    fn chunk_batch_codecs_carry_the_native_schema() {
        let frames = play_frames();
        let mut cur = Cursor::new(frames[37].1.as_slice());
        assert_eq!(read_varint(&mut cur).unwrap(), 9);
        let frame = encode_chunk_batch_finished(9);
        let (id, payload) = read_frame(&mut Cursor::new(frame)).expect("batch finished");
        assert_eq!(id, 11);
        assert_eq!(payload, frames[37].1);

        let frame = encode_chunk_batch_received(25.0);
        let (id, payload) = read_frame(&mut Cursor::new(frame)).expect("batch received");
        assert_eq!(id, 11);
        assert_eq!(payload.len(), 4);
        assert_eq!(decode_chunk_batch_received(&payload).unwrap(), 25.0);
        assert!(decode_chunk_batch_received(&[0x01]).is_err());
    }
}
