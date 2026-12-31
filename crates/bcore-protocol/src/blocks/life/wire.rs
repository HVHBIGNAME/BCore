use bcore_core::{varint::encode_varint, BlockPos};

use super::Damage;
use crate::entity::{encode_entity_metadata, MetadataEntry};
use crate::gameplay::GameMode;
use crate::join::PLAY_LOGIN_ENTITY_ID as PLAYER;
use crate::packet::{write_packet, write_string};
use crate::protocol::{Packet, ProtocolVersion};

fn frame(packet: Packet, body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::new();
    write_packet(&mut frame, packet.id(ProtocolVersion::V26_2), body);
    frame
}

fn entity() -> Vec<u8> {
    let mut out = Vec::new();
    encode_varint(PLAYER, &mut out);
    out
}

pub(super) fn damage(kind: Damage) -> Vec<u8> {
    // The synchronized minecraft:damage_type order is equal in both captures.
    let id = match kind {
        Damage::Fall => 10,
        Damage::Kill => 19,
        Damage::Magic => 27,
        Damage::Void => 32,
        Damage::Starve => 40,
        Damage::Wither => 49,
    };
    let mut data = entity();
    data.extend([id, 0, 0, 0]); // no causing entity, direct entity or source position
    frame(Packet::PlayDamageEvent, &data)
}

pub(super) fn hurt() -> Vec<u8> {
    let mut data = entity();
    data.extend(0f32.to_be_bytes());
    frame(Packet::PlayHurtAnimation, &data)
}

pub(super) fn death(message: &str) -> Vec<u8> {
    let mut data = entity();
    data.extend(crate::nbt::encode_text(message));
    frame(Packet::PlayPlayerCombatKill, &data)
}

pub(super) fn respawn(seed_hash: i64, mode: GameMode, death: Option<[f64; 3]>) -> Vec<u8> {
    let mut data = vec![0];
    write_string("minecraft:overworld", &mut data);
    data.extend(seed_hash.to_be_bytes());
    data.extend([mode.id() as u8, 0xff, 0, 0, u8::from(death.is_some())]);
    if let Some([x, y, z]) = death {
        let pos = BlockPos::new(
            x.floor() as i32,
            (y.floor() as i32).clamp(-2048, 2047),
            z.floor() as i32,
        );
        write_string("minecraft:overworld", &mut data);
        data.extend(super::super::packets::packed_pos(pos));
    }
    data.extend([0, crate::chunk::SEA_LEVEL as u8, 0]);
    frame(Packet::PlayRespawn, &data)
}

pub(super) fn entity_event(event: u8) -> Vec<u8> {
    let mut data = PLAYER.to_be_bytes().to_vec();
    data.push(event);
    frame(Packet::PlayEntityEvent, &data)
}

pub(super) fn held(slot: u8) -> Vec<u8> {
    frame(Packet::PlaySetHeldSlot, &[slot])
}

pub(super) fn using(hand: Option<u8>) -> Vec<u8> {
    let flags = hand.map_or(0, |h| 1 | h << 1);
    encode_entity_metadata(
        PLAYER,
        &[MetadataEntry {
            index: 8,
            type_id: 0,
            value: vec![flags],
        }],
    )
}

pub(super) fn xp(progress: f32, level: i32, total: i32) -> Vec<u8> {
    let mut data = progress.to_be_bytes().to_vec();
    encode_varint(level, &mut data);
    encode_varint(total, &mut data);
    frame(Packet::PlaySetExperience, &data)
}

pub(super) fn effect(id: i32, amplifier: u8, ticks: i32, visible: bool, first: bool) -> Vec<u8> {
    let mut data = entity();
    encode_varint(id, &mut data);
    encode_varint(i32::from(amplifier), &mut data);
    encode_varint(ticks, &mut data);
    data.push((if visible { 6 } else { 0 }) | (if first { 8 } else { 0 }));
    frame(Packet::PlayUpdateMobEffect, &data)
}

pub(super) fn remove_effect(id: i32) -> Vec<u8> {
    let mut data = entity();
    encode_varint(id, &mut data);
    frame(Packet::PlayRemoveMobEffect, &data)
}
