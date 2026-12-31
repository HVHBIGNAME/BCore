//! Internal 776 packets. The play stream remaps the block and sound registries.
use bcore_core::{varint::encode_varint, BlockPos};

use super::{frame, packed_pos};
use crate::nbt::{write_nbt_string, TAG_COMPOUND, TAG_END, TAG_STRING};
use crate::protocol::{Packet, ProtocolVersion::V26_2};

pub(in crate::blocks) fn open(window: i32) -> Vec<u8> {
    let mut body = Vec::new();
    encode_varint(window, &mut body);
    encode_varint(2, &mut body); // GENERIC_9x3
    body.extend([TAG_COMPOUND, TAG_STRING]);
    write_nbt_string("translate", &mut body);
    write_nbt_string("container.chest", &mut body);
    body.push(TAG_END);
    frame(Packet::PlayOpenScreen.id(V26_2), &body)
}

pub(in crate::blocks) fn close(window: i32) -> Vec<u8> {
    let mut body = Vec::new();
    encode_varint(window, &mut body);
    frame(Packet::PlayContainerCloseClientbound.id(V26_2), &body)
}

pub(in crate::blocks) fn lid(pos: BlockPos, viewers: u8) -> Vec<u8> {
    let mut body = packed_pos(pos).to_vec();
    body.extend([1, viewers]);
    let id = bcore_registry::registry_id("BLOCK", "minecraft:chest").expect("chest block");
    encode_varint(id as i32, &mut body);
    frame(Packet::PlayBlockEvent.id(V26_2), &body)
}

pub(in crate::blocks) fn sound(pos: BlockPos, opening: bool, pitch: f32, seed: i64) -> Vec<u8> {
    let mut body = Vec::new();
    // Pinned 776 SoundEvent holder IDs include the +1 network offset.
    encode_varint(if opening { 350 } else { 348 }, &mut body);
    body.push(4); // BLOCKS
    for axis in [pos.x, pos.y, pos.z] {
        body.extend((axis * 8 + 4).to_be_bytes());
    }
    body.extend(0.5f32.to_be_bytes());
    body.extend(pitch.to_be_bytes());
    body.extend(seed.to_be_bytes());
    frame(Packet::PlaySound.id(V26_2), &body)
}
