//! Internal 776 packets. The play stream remaps the block and sound registries.
use bcore_core::{varint::encode_varint, BlockPos};
use bcore_worldgen::block_entity::ChestKind;
use bcore_worldgen::generation::ChestLayout;

use super::{frame, packed_pos};
use crate::nbt::{write_nbt_string, TAG_COMPOUND, TAG_END, TAG_STRING};
use crate::protocol::{Packet, ProtocolVersion::V26_2};

pub(in crate::blocks) fn open(window: i32, layout: ChestLayout) -> Vec<u8> {
    let (menu, title) = if layout.second().is_some() {
        (5, "container.chestDouble") // GENERIC_9x6
    } else {
        (2, "container.chest") // GENERIC_9x3
    };
    let mut body = Vec::new();
    encode_varint(window, &mut body);
    encode_varint(menu, &mut body);
    body.extend([TAG_COMPOUND, TAG_STRING]);
    write_nbt_string("translate", &mut body);
    write_nbt_string(title, &mut body);
    body.push(TAG_END);
    frame(Packet::PlayOpenScreen.id(V26_2), &body)
}

pub(in crate::blocks) fn close(window: i32) -> Vec<u8> {
    let mut body = Vec::new();
    encode_varint(window, &mut body);
    frame(Packet::PlayContainerCloseClientbound.id(V26_2), &body)
}

pub(in crate::blocks) fn lid(pos: BlockPos, kind: ChestKind, viewers: u8) -> Vec<u8> {
    let mut body = packed_pos(pos).to_vec();
    body.extend([1, viewers]);
    let id = bcore_registry::registry_id("BLOCK", kind.id()).expect("chest block");
    encode_varint(id as i32, &mut body);
    frame(Packet::PlayBlockEvent.id(V26_2), &body)
}

pub(in crate::blocks) fn sound(center: [f64; 3], opening: bool, pitch: f32, seed: i64) -> Vec<u8> {
    block_sound(center, if opening { 350 } else { 348 }, 0.5, pitch, seed)
}

pub(in crate::blocks) fn place_sound(pos: BlockPos, seed: i64) -> Vec<u8> {
    let center = [pos.x, pos.y, pos.z].map(|v| f64::from(v) + 0.5);
    block_sound(center, 1857, 1., 0.8, seed) // minecraft:block.wood.place
}

fn block_sound(center: [f64; 3], holder: i32, volume: f32, pitch: f32, seed: i64) -> Vec<u8> {
    let mut body = Vec::new();
    // Pinned 776 SoundEvent holder IDs include the +1 network offset.
    encode_varint(holder, &mut body);
    body.push(4); // BLOCKS
    for axis in center {
        body.extend(((axis * 8.) as i32).to_be_bytes());
    }
    body.extend(volume.to_be_bytes());
    body.extend(pitch.to_be_bytes());
    body.extend(seed.to_be_bytes());
    frame(Packet::PlaySound.id(V26_2), &body)
}
