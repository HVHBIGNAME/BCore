//! Shared block actions and menus. Item IDs are translated at the stream boundary.
use std::io::{Cursor, Read};

use bcore_core::{varint::encode_varint, BlockPos, ChunkPos};
use bcore_worldgen::loot::ItemStack;

use crate::packet::{read_varint, write_packet, PacketError};
use crate::protocol::ProtocolVersion;

pub(super) mod chest;
mod click;
pub(crate) use click::remap_click_26_3;
pub use click::{Click, ClickKind};

pub const SB_CLIENT_COMMAND: i32 = 12;
pub const SB_CONTAINER_CLICK: i32 = 18;
pub const SB_CONTAINER_CLOSE: i32 = 19;
pub const SB_PLAYER_ACTION: i32 = 41;
pub const SB_PLAYER_COMMAND: i32 = 42;
pub const SB_PLAYER_INPUT: i32 = 43;
pub const SB_SET_CARRIED_ITEM: i32 = 53;
pub const SB_SET_CREATIVE_SLOT: i32 = 56;
pub const SB_USE_ITEM_ON: i32 = 66;
pub const SB_USE_ITEM: i32 = 67;
pub const CB_BLOCK_ACK: i32 = 4;
pub const CB_BLOCK_DESTRUCTION: i32 = 5;
pub const CB_BLOCK_UPDATE: i32 = 8;
pub const CB_LIGHT_UPDATE: i32 = 48;
pub const CB_PLAYER_INVENTORY: i32 = 108;
pub const CB_CONTAINER_CONTENT: i32 = 18;
pub const PLAYER_MENU_SLOTS: usize = 46;
pub const INITIAL_STATE_ID: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimpleStack {
    pub item: u32,
    pub count: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockHit {
    pub pos: BlockPos,
    pub face: u8,
    pub offsets: [f32; 3],
    pub inside: bool,
    pub world_border: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockPacket {
    /// New in protocol 777. Only changes the face used for mining effects.
    ChangeDestroyDirection {
        pos: BlockPos,
        face: u8,
        sequence: i32,
    },
    Respawn,
    Input {
        flags: u8,
    },
    Sprint {
        enabled: bool,
    },
    Use {
        hand: u8,
        sequence: i32,
    },
    Action {
        action: u8,
        pos: BlockPos,
        face: u8,
        sequence: i32,
    },
    Place {
        hand: u8,
        hit: BlockHit,
        sequence: i32,
    },
    Carried {
        slot: u8,
    },
    Creative {
        /// Inventory index, not the corresponding player menu index.
        slot: u8,
        stack: Option<SimpleStack>,
    },
    Click(Click),
    Close {
        window: i32,
    },
}

fn bytes<const N: usize>(input: &mut Cursor<&[u8]>) -> Result<[u8; N], PacketError> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn bounded(
    input: &mut Cursor<&[u8]>,
    maximum: i32,
    error: &'static str,
) -> Result<i32, PacketError> {
    let value = read_varint(input)?;
    if !(0..=maximum).contains(&value) {
        return Err(PacketError::Malformed(error));
    }
    Ok(value)
}

fn position(input: &mut Cursor<&[u8]>) -> Result<BlockPos, PacketError> {
    let packed = i64::from_be_bytes(bytes(input)?);
    Ok(BlockPos::new(
        (packed >> 38) as i32,
        ((packed << 52) >> 52) as i32,
        ((packed << 26) >> 38) as i32,
    ))
}

fn boolean(input: &mut Cursor<&[u8]>) -> Result<bool, PacketError> {
    match bytes::<1>(input)?[0] {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(PacketError::Malformed("invalid block-hit boolean")),
    }
}

fn creative(
    input: &mut Cursor<&[u8]>,
    version: ProtocolVersion,
) -> Result<BlockPacket, PacketError> {
    let slot = match i16::from_be_bytes(bytes(input)?) {
        index @ 9..=35 => index as u8,
        index @ 36..=44 => (index - 36) as u8,
        45 => 40,
        _ => {
            return Err(PacketError::Malformed(
                "unsupported creative inventory slot",
            ))
        }
    };
    let count = bounded(input, 64, "invalid creative stack count")? as u8;
    let stack = if count == 0 {
        None
    } else {
        let native = bounded(input, i32::MAX, "invalid creative item ID")? as u32;
        let item = match version {
            ProtocolVersion::V26_2 => bcore_registry::registry_key("ITEM", native).map(|_| native),
            ProtocolVersion::V26_3 => bcore_registry::remap_26_3_item_to_gameplay(native),
        }
        .filter(|&id| id != 0)
        .ok_or(PacketError::Malformed("invalid creative item ID"))?;
        let added = read_varint(input)?;
        let removed = read_varint(input)?;
        if added != 0 || removed != 0 {
            return Err(PacketError::Malformed(
                "patched creative stacks are not supported",
            ));
        }
        Some(SimpleStack { item, count })
    };
    Ok(BlockPacket::Creative { slot, stack })
}

fn place(input: &mut Cursor<&[u8]>) -> Result<BlockPacket, PacketError> {
    let hand = bounded(input, 1, "invalid interaction hand")? as u8;
    let pos = position(input)?;
    let face = bounded(input, 5, "invalid block face")? as u8;
    let offsets = [
        f32::from_be_bytes(bytes(input)?),
        f32::from_be_bytes(bytes(input)?),
        f32::from_be_bytes(bytes(input)?),
    ];
    let inside = boolean(input)?;
    let world_border = boolean(input)?;
    let sequence = bounded(input, i32::MAX, "negative block sequence")?;
    Ok(BlockPacket::Place {
        hand,
        hit: BlockHit {
            pos,
            face,
            offsets,
            inside,
            world_border,
        },
        sequence,
    })
}

pub(crate) fn player_action(
    data: &[u8],
    version: crate::protocol::ProtocolVersion,
) -> Result<BlockPacket, PacketError> {
    use crate::protocol::ProtocolVersion;
    let mut input = Cursor::new(data);
    let action = bounded(&mut input, 8, "invalid player action")? as u8;
    let pos = position(&mut input)?;
    let face = bytes::<1>(&mut input)?[0];
    if face > 5 {
        return Err(PacketError::Malformed("invalid block face"));
    }
    let sequence = bounded(&mut input, i32::MAX, "negative block sequence")?;
    if input.position() != data.len() as u64 {
        return Err(PacketError::Malformed("trailing player action"));
    }
    // START stayed at zero. Protocol 777 inserted CHANGE before ABORT, so
    // RELEASE_USE_ITEM (6) must never be interpreted as an offhand swap.
    let action = match (version, action) {
        (ProtocolVersion::V26_2, 8) => return Err(PacketError::Malformed("invalid legacy action")),
        (ProtocolVersion::V26_2, _) | (_, 0) => action,
        (ProtocolVersion::V26_3, 1) => {
            return Ok(BlockPacket::ChangeDestroyDirection {
                pos,
                face,
                sequence,
            })
        }
        (ProtocolVersion::V26_3, _) => action - 1,
    };
    Ok(BlockPacket::Action {
        action,
        pos,
        face,
        sequence,
    })
}

pub(crate) fn remap_player_action_26_3(payload: &[u8]) -> Option<Vec<u8>> {
    let BlockPacket::Action {
        action,
        pos,
        face,
        sequence,
    } = player_action(payload, crate::protocol::ProtocolVersion::V26_3).ok()?
    else {
        return None;
    };
    let mut out = vec![action];
    out.extend(packed_pos(pos));
    out.push(face);
    encode_varint(sequence, &mut out);
    Some(out)
}

pub fn parse(id: i32, data: &[u8]) -> Result<Option<BlockPacket>, PacketError> {
    parse_for(ProtocolVersion::V26_2, id, data)
}

/// `id` is the common packet discriminator; item-bearing bodies are native.
pub(crate) fn parse_for(
    version: ProtocolVersion,
    id: i32,
    data: &[u8],
) -> Result<Option<BlockPacket>, PacketError> {
    let mut input = Cursor::new(data);
    let packet = match id {
        SB_CLIENT_COMMAND => {
            let request = bounded(&mut input, 2, "invalid client command")?;
            if input.position() != data.len() as u64 {
                return Err(PacketError::Malformed("trailing client command"));
            }
            if request != 0 {
                return Ok(None);
            }
            BlockPacket::Respawn
        }
        SB_PLAYER_COMMAND => {
            let entity = read_varint(&mut input)?;
            let action = bounded(&mut input, 6, "invalid player command")?;
            read_varint(&mut input)?;
            if input.position() != data.len() as u64 {
                return Err(PacketError::Malformed("trailing player command"));
            }
            if entity != crate::join::PLAY_LOGIN_ENTITY_ID || !matches!(action, 1 | 2) {
                return Ok(None);
            }
            BlockPacket::Sprint {
                enabled: action == 1,
            }
        }
        SB_PLAYER_INPUT => BlockPacket::Input {
            flags: bytes::<1>(&mut input)?[0],
        },
        SB_USE_ITEM => {
            let hand = bounded(&mut input, 1, "invalid interaction hand")? as u8;
            let sequence = bounded(&mut input, i32::MAX, "negative use sequence")?;
            let yaw = f32::from_be_bytes(bytes(&mut input)?);
            let pitch = f32::from_be_bytes(bytes(&mut input)?);
            if !yaw.is_finite() || !pitch.is_finite() {
                return Err(PacketError::Malformed("invalid use rotation"));
            }
            BlockPacket::Use { hand, sequence }
        }
        SB_CONTAINER_CLICK => BlockPacket::Click(click::decode(&mut input, version, None)?),
        SB_CONTAINER_CLOSE => BlockPacket::Close {
            window: bounded(&mut input, i32::MAX, "invalid window id")?,
        },
        SB_PLAYER_ACTION => return player_action(data, version).map(Some),
        SB_USE_ITEM_ON => place(&mut input)?,
        SB_SET_CARRIED_ITEM => {
            let slot = i16::from_be_bytes(bytes(&mut input)?);
            if !(0..=8).contains(&slot) {
                return Err(PacketError::Malformed("invalid carried slot"));
            }
            BlockPacket::Carried { slot: slot as u8 }
        }
        SB_SET_CREATIVE_SLOT => creative(&mut input, version)?,
        _ => return Ok(None),
    };
    if input.position() != data.len() as u64 {
        return Err(PacketError::Malformed("trailing block-action payload"));
    }
    Ok(Some(packet))
}

fn frame(id: i32, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::new();
    write_packet(&mut frame, id, payload);
    frame
}

pub fn encode_ack(sequence: i32) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(sequence, &mut payload);
    frame(CB_BLOCK_ACK, &payload)
}

pub(super) fn sound(
    center: [f64; 3],
    holder: i32,
    source: u8,
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    use crate::protocol::{Packet, ProtocolVersion};
    let mut body = Vec::new();
    // The pinned 776 SoundEvent holders include the +1 network offset.
    encode_varint(holder, &mut body);
    body.push(source);
    for axis in center {
        body.extend(((axis * 8.) as i32).to_be_bytes());
    }
    body.extend(volume.to_be_bytes());
    body.extend(pitch.to_be_bytes());
    body.extend(seed.to_be_bytes());
    frame(Packet::PlaySound.id(ProtocolVersion::V26_2), &body)
}

pub(super) fn packed_pos(pos: BlockPos) -> [u8; 8] {
    (((pos.x as u64 & 0x3ff_ffff) << 38)
        | ((pos.z as u64 & 0x3ff_ffff) << 12)
        | (pos.y as u64 & 0xfff))
        .to_be_bytes()
}

pub(super) fn encode_cracks(id: i32, pos: BlockPos, stage: u8) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(id, &mut payload);
    payload.extend_from_slice(&packed_pos(pos));
    payload.push(stage);
    frame(CB_BLOCK_DESTRUCTION, &payload)
}

pub(super) fn mining_event(pos: BlockPos, face: u8, sound: bool) -> Vec<u8> {
    level_event(pos, if sound { 2020 } else { 2019 }, i32::from(face))
}

pub(super) fn break_event(pos: BlockPos, state: u32) -> Vec<u8> {
    level_event(pos, 2001, state as i32)
}

fn level_event(pos: BlockPos, kind: i32, data: i32) -> Vec<u8> {
    use crate::protocol::{Packet, ProtocolVersion};
    let mut body = kind.to_be_bytes().to_vec();
    body.extend(packed_pos(pos));
    body.extend(data.to_be_bytes());
    body.push(0);
    frame(Packet::PlayLevelEvent.id(ProtocolVersion::V26_2), &body)
}

pub fn encode_block_update(pos: BlockPos, state: u32) -> Vec<u8> {
    let mut payload = packed_pos(pos).to_vec();
    encode_varint(state as i32, &mut payload);
    frame(CB_BLOCK_UPDATE, &payload)
}

pub fn encode_inventory(slot: u8, stack: Option<SimpleStack>) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(i32::from(slot), &mut payload);
    write_stack(&mut payload, stack);
    frame(CB_PLAYER_INVENTORY, &payload)
}

pub(super) fn inventory_slot(slot: u8, stack: Option<&ItemStack>) -> Vec<u8> {
    let mut payload = vec![slot];
    super::stack::write(&mut payload, stack);
    frame(CB_PLAYER_INVENTORY, &payload)
}

pub(super) fn menu_content<'a>(
    window: i32,
    state: i32,
    slots: impl Iterator<Item = &'a Option<ItemStack>>,
    cursor: Option<&ItemStack>,
) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(window, &mut payload);
    encode_varint(state, &mut payload);
    let len = slots.size_hint();
    assert_eq!(len.1, Some(len.0));
    encode_varint(len.0 as i32, &mut payload);
    for slot in slots {
        super::stack::write(&mut payload, slot.as_ref());
    }
    super::stack::write(&mut payload, cursor);
    frame(CB_CONTAINER_CONTENT, &payload)
}

pub(super) fn write_stack(payload: &mut Vec<u8>, stack: Option<SimpleStack>) {
    if let Some(stack) = stack {
        encode_varint(i32::from(stack.count), payload);
        encode_varint(stack.item as i32, payload);
        payload.extend_from_slice(&[0, 0]);
    } else {
        payload.push(0);
    }
}

pub fn encode_content(
    state: i32,
    slots: &[Option<SimpleStack>; PLAYER_MENU_SLOTS],
    cursor: Option<SimpleStack>,
) -> Vec<u8> {
    let mut payload = vec![0]; // player menu
    encode_varint(state, &mut payload);
    encode_varint(PLAYER_MENU_SLOTS as i32, &mut payload);
    for stack in slots {
        write_stack(&mut payload, *stack);
    }
    write_stack(&mut payload, cursor);
    frame(CB_CONTAINER_CONTENT, &payload)
}

#[cfg(test)]
pub(crate) fn initial_inventory() -> Vec<u8> {
    super::inventory::Inventory::default().content()
}

pub(super) fn encode_light(pos: ChunkPos, data: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_varint(pos.x, &mut payload);
    encode_varint(pos.z, &mut payload);
    payload.extend_from_slice(data);
    frame(CB_LIGHT_UPDATE, &payload)
}

pub fn adjacent(pos: BlockPos, face: u8) -> BlockPos {
    let [x, y, z] = match face {
        0 => [0, -1, 0],
        1 => [0, 1, 0],
        2 => [0, 0, -1],
        3 => [0, 0, 1],
        4 => [-1, 0, 0],
        5 => [1, 0, 0],
        _ => unreachable!("validated block face"),
    };
    BlockPos::new(pos.x + x, pos.y + y, pos.z + z)
}

pub fn hit_is_valid(hit: BlockHit) -> bool {
    !hit.world_border
        && hit
            .offsets
            .into_iter()
            .all(|value| value.is_finite() && (f64::from(value) - 0.5).abs() < 1.0000001)
}

pub fn within_reach(eyes: [f64; 3], pos: BlockPos, range: f64) -> bool {
    if !eyes.into_iter().all(f64::is_finite) || !range.is_finite() || range <= 0.0 {
        return false;
    }
    let mut distance = 0.0;
    for (point, lower) in eyes.into_iter().zip([pos.x, pos.y, pos.z]) {
        let lower = f64::from(lower);
        let difference = (lower - point).max(0.0).max(point - (lower + 1.0));
        distance += difference * difference;
    }
    distance < range * range
}
