//! Entity state and clientbound entity packets for protocol 776.

use bcore_core::varint::encode_varint;
use bcore_registry::entity_type;
use bcore_worldgen::generated_entity::GeneratedEntity;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::packet::write_packet;

mod mob;
pub use mob::{GenerationMobCatalog, LoadedGeneratedMob};

pub const CB_SPAWN_ENTITY: i32 = 0x01;
pub const CB_ENTITY_METADATA: i32 = 0x63;
pub const CB_REMOVE_ENTITIES: i32 = 0x4d;
pub const CB_ENTITY_TELEPORT: i32 = 0x7d;
pub const CB_ENTITY_ATTRIBUTES: i32 = 0x83;
pub const CB_ENTITY_EQUIPMENT: i32 = 0x66;
pub const CB_TAKE_ITEM: i32 = 124;

/// Monotonically allocates non-negative runtime entity ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityIdAllocator {
    next: i32,
}

impl EntityIdAllocator {
    pub fn new(first: i32) -> Self {
        assert!(first >= 0, "entity ids must be non-negative");
        Self { next: first }
    }

    pub fn allocate(&mut self) -> i32 {
        let id = self.next;
        self.next = self.next.checked_add(1).expect("entity id exhausted");
        id
    }
}

impl Default for EntityIdAllocator {
    fn default() -> Self {
        Self::new(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemEntity {
    pub id: i32,
    pub position: Position,
    pub owner: Option<[u8; 16]>,
    pub age: i16,
    /// Entity-type registry id, separate from the runtime entity id.
    pub entity_type: i32,
}

impl ItemEntity {
    pub fn new(id: i32, position: Position) -> Self {
        Self {
            id,
            position,
            owner: None,
            age: 0,
            entity_type: entity_type::ITEM as i32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobKind {
    Zombie,
    Cow,
}

impl MobKind {
    pub fn entity_type(self) -> i32 {
        match self {
            Self::Cow => entity_type::COW as i32,
            Self::Zombie => entity_type::ZOMBIE as i32,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MobEntity {
    pub id: i32,
    pub kind: MobKind,
    pub position: Position,
    pub health: f32,
}

impl MobEntity {
    pub fn new(id: i32, kind: MobKind, position: Position) -> Self {
        Self {
            id,
            kind,
            position,
            health: 20.0,
        }
    }
}

/// Encode clientbound `spawn_entity`: id, UUID, type, position, velocity,
/// three angles and object data. UUID is supplied to keep output deterministic.
pub fn encode_spawn_entity(
    id: i32,
    uuid: [u8; 16],
    entity_type: i32,
    position: Position,
) -> Vec<u8> {
    encode_spawn_entity_rotated(id, uuid, entity_type, position, [0.0; 2], 0.0)
}

/// Native Mth.packDegrees uses f32 multiplication/division followed by floor,
/// including for negative angles. The saved body rotation supplies the load pose.
pub fn encode_spawn_entity_rotated(
    id: i32,
    uuid: [u8; 16],
    entity_type: i32,
    position: Position,
    rotation: [f32; 2],
    head_yaw: f32,
) -> Vec<u8> {
    encode_spawn_entity_moving(id, uuid, entity_type, position, [0.; 3], rotation, head_yaw)
}

/// LpVec3: a shared integer scale, three unsigned 15-bit axes and an optional
/// VarInt for the high scale bits. The first two bytes precede a big-endian Int.
fn write_velocity(motion: [f64; 3], out: &mut Vec<u8>) {
    const MAX: f64 = ((1u64 << 34) - 1) as f64;
    let axes = motion.map(|v| if v.is_nan() { 0. } else { v.clamp(-MAX, MAX) });
    let peak = axes.into_iter().map(f64::abs).fold(0., f64::max);
    if peak < 1. / 32766. {
        out.push(0);
        return;
    }
    let scale = peak.ceil() as u64;
    let [x, y, z] = axes.map(|v| ((v / scale as f64 + 1.) * 16383.).round() as u64);
    let high = scale >> 2;
    let packed = (scale & 3) | (u64::from(high != 0) << 2) | (x << 3) | (y << 18) | (z << 33);
    out.extend((packed as u16).to_le_bytes());
    out.extend(((packed >> 16) as u32).to_be_bytes());
    if high != 0 {
        encode_varint(high as i32, out);
    }
}

pub(crate) fn encode_entity_motion(id: i32, motion: [f64; 3]) -> Vec<u8> {
    use crate::protocol::{Packet, ProtocolVersion};
    let mut data = Vec::new();
    encode_varint(id, &mut data);
    write_velocity(motion, &mut data);
    let mut packet = Vec::new();
    write_packet(
        &mut packet,
        Packet::PlaySetEntityMotion.id(ProtocolVersion::V26_2),
        &data,
    );
    packet
}

pub(crate) fn encode_spawn_entity_moving(
    id: i32,
    uuid: [u8; 16],
    entity_type: i32,
    position: Position,
    motion: [f64; 3],
    rotation: [f32; 2],
    head_yaw: f32,
) -> Vec<u8> {
    let mut data = Vec::new();
    encode_varint(id, &mut data);
    data.extend_from_slice(&uuid);
    encode_varint(entity_type, &mut data);
    data.extend_from_slice(&position.x.to_be_bytes());
    data.extend_from_slice(&position.y.to_be_bytes());
    data.extend_from_slice(&position.z.to_be_bytes());
    write_velocity(motion, &mut data);
    let angle = |v: f32| (v * 256.0 / 360.0).floor() as i32 as u8;
    data.extend_from_slice(&[angle(rotation[1]), angle(rotation[0]), angle(head_yaw)]);
    encode_varint(0, &mut data); // objectData
    let mut packet = Vec::new();
    write_packet(&mut packet, CB_SPAWN_ENTITY, &data);
    packet
}

/// A raw metadata entry. `value` must already use the selected protocol type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataEntry {
    pub index: u8,
    pub type_id: i32,
    pub value: Vec<u8>,
}

/// Encode `entity_metadata`; entries are terminated by 0xff.
pub fn encode_entity_metadata(id: i32, entries: &[MetadataEntry]) -> Vec<u8> {
    let mut data = Vec::new();
    encode_varint(id, &mut data);
    for entry in entries {
        data.push(entry.index);
        encode_varint(entry.type_id, &mut data);
        data.extend_from_slice(&entry.value);
    }
    data.push(0xff);
    let mut packet = Vec::new();
    write_packet(&mut packet, CB_ENTITY_METADATA, &data);
    packet
}

pub fn encode_entity_teleport(
    id: i32,
    position: Position,
    yaw: f32,
    pitch: f32,
    on_ground: bool,
) -> Vec<u8> {
    encode_entity_teleport_moving(id, position, [0.; 3], yaw, pitch, on_ground)
}

pub(crate) fn encode_entity_teleport_moving(
    id: i32,
    position: Position,
    motion: [f64; 3],
    yaw: f32,
    pitch: f32,
    on_ground: bool,
) -> Vec<u8> {
    let mut data = Vec::new();
    encode_varint(id, &mut data);
    data.extend_from_slice(&position.x.to_be_bytes());
    data.extend_from_slice(&position.y.to_be_bytes());
    data.extend_from_slice(&position.z.to_be_bytes());
    for value in motion {
        data.extend(value.to_be_bytes());
    }
    data.extend_from_slice(&yaw.to_be_bytes());
    data.extend_from_slice(&pitch.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes()); // no relative fields
    data.push(u8::from(on_ground));
    let mut packet = Vec::new();
    write_packet(&mut packet, CB_ENTITY_TELEPORT, &data);
    packet
}

pub fn encode_remove_entities(ids: &[i32]) -> Vec<u8> {
    let mut data = Vec::new();
    encode_varint(ids.len() as i32, &mut data);
    for &id in ids {
        encode_varint(id, &mut data);
    }
    let mut packet = Vec::new();
    write_packet(&mut packet, CB_REMOVE_ENTITIES, &data);
    packet
}

pub fn encode_take_item(id: i32, player: i32, count: u8) -> Vec<u8> {
    let mut data = Vec::new();
    for value in [id, player, i32::from(count)] {
        encode_varint(value, &mut data);
    }
    let mut packet = Vec::new();
    write_packet(&mut packet, CB_TAKE_ITEM, &data);
    packet
}

/// Runtime identity is shared by viewers, independently of feature-placement RNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrackedEntity {
    pub id: i32,
    pub uuid: [u8; 16],
    pub generated: GeneratedEntity,
}

/// Generated mobs, minecarts and runtime drops share one namespace.
pub(crate) fn next_runtime_id() -> i32 {
    static NEXT: AtomicI32 = AtomicI32::new(crate::join::PLAY_LOGIN_ENTITY_ID + 1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .expect("entity id exhausted")
}

impl TrackedEntity {
    pub fn new(seed: i64, chunk: (i32, i32), ordinal: usize, generated: GeneratedEntity) -> Self {
        let id = next_runtime_id();
        let mut digest = Sha256::new();
        digest.update(b"BCore generated entity identity v1\0");
        digest.update(seed.to_le_bytes());
        digest.update(chunk.0.to_le_bytes());
        digest.update(chunk.1.to_le_bytes());
        digest.update((ordinal as u64).to_le_bytes());
        digest.update(generated_entity_type(&generated).to_le_bytes());
        for coordinate in generated.block_pos() {
            digest.update(coordinate.to_le_bytes());
        }
        let uuid = match &generated {
            GeneratedEntity::ChestMinecart { loot_seed, .. } => {
                digest.update(loot_seed.to_le_bytes());
                let mut uuid: [u8; 16] = digest.finalize()[..16].try_into().unwrap();
                uuid[6] = (uuid[6] & 0x0f) | 0x80;
                uuid[8] = (uuid[8] & 0x3f) | 0x80;
                uuid
            }
            GeneratedEntity::Mob(mob) => mob.uuid(),
        };
        Self {
            id,
            uuid,
            generated,
        }
    }

    pub fn spawn_packet(&self) -> Vec<u8> {
        let [x, y, z] = self.generated.position();
        let rotation = match &self.generated {
            GeneratedEntity::Mob(mob) => mob.rotation(),
            _ => [0.0; 2],
        };
        let head_yaw = match &self.generated {
            GeneratedEntity::Mob(mob) => mob::loaded_head_yaw(mob.kind(), rotation[0]),
            _ => rotation[0],
        };
        encode_spawn_entity_rotated(
            self.id,
            self.uuid,
            generated_entity_type(&self.generated) as i32,
            Position { x, y, z },
            rotation,
            head_yaw,
        )
    }

    pub fn pairing_packets(&self) -> Result<Vec<u8>, crate::packet::PacketError> {
        match &self.generated {
            GeneratedEntity::Mob(mob) => LoadedGeneratedMob::load(mob)?.pairing_packets(self.id),
            _ => Ok(self.spawn_packet()),
        }
    }
}

fn generated_entity_type(entity: &GeneratedEntity) -> u32 {
    match entity {
        GeneratedEntity::ChestMinecart { .. } => entity_type::CHEST_MINECART,
        GeneratedEntity::Mob(mob) => mob::entity_type(mob.kind()),
    }
}

pub(crate) type TrackedEntities = Arc<[TrackedEntity]>;

/// Payloads and active views own the entities; this index holds only weak refs.
#[derive(Debug, Default)]
pub(crate) struct EntityTracker {
    chunks: Mutex<HashMap<(i32, i32), Weak<[TrackedEntity]>>>,
}

impl EntityTracker {
    pub fn for_chunk(
        &self,
        seed: i64,
        chunk: (i32, i32),
        data: &[GeneratedEntity],
    ) -> TrackedEntities {
        if data.is_empty() {
            return Arc::from([]);
        }
        let mut chunks = self.chunks.lock().expect("entity tracker lock");
        if let Some(existing) = chunks.get(&chunk).and_then(Weak::upgrade) {
            if existing.len() == data.len()
                && existing
                    .iter()
                    .zip(data)
                    .all(|(old, new)| old.generated == *new)
            {
                return existing;
            }
        }
        let tracked: TrackedEntities = data
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, data)| TrackedEntity::new(seed, chunk, index, data))
            .collect::<Vec<_>>()
            .into();
        if chunks.len() >= 8192 {
            chunks.retain(|_, entities| entities.strong_count() != 0);
        }
        chunks.insert(chunk, Arc::downgrade(&tracked));
        tracked
    }

    pub fn prune(&self) {
        self.chunks
            .lock()
            .expect("entity tracker lock")
            .retain(|_, entities| entities.strong_count() != 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::read_frame;
    use std::io::Cursor;

    fn body(packet: Vec<u8>, id: i32) -> Vec<u8> {
        let (actual, payload) = read_frame(&mut Cursor::new(packet)).unwrap();
        assert_eq!(actual, id);
        payload
    }

    #[test]
    fn allocator_is_monotonic() {
        let mut a = EntityIdAllocator::new(7);
        assert_eq!([a.allocate(), a.allocate(), a.allocate()], [7, 8, 9]);
    }

    #[test]
    fn spawn_has_protocol_fields() {
        let p = Position {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        };
        let b = body(
            encode_spawn_entity(4, [0xabu8; 16], 151, p),
            CB_SPAWN_ENTITY,
        );
        assert_eq!(&b[..1], &[4]);
        assert_eq!(&b[1..17], &[0xab; 16]);
        assert_eq!(b.len(), 1 + 16 + 2 + 24 + 1 + 3 + 1);
    }

    #[test]
    fn metadata_is_terminated() {
        let b = body(
            encode_entity_metadata(
                3,
                &[MetadataEntry {
                    index: 0,
                    type_id: 0,
                    value: vec![1],
                }],
            ),
            CB_ENTITY_METADATA,
        );
        assert_eq!(&b[b.len() - 2..], &[1, 0xff]);
    }

    #[test]
    fn teleport_and_remove_encode_ids() {
        let p = Position {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        assert_eq!(
            body(
                encode_entity_teleport(5, p, 0.0, 0.0, true),
                CB_ENTITY_TELEPORT
            )[0],
            5
        );
        let b = body(encode_remove_entities(&[5, 130]), CB_REMOVE_ENTITIES);
        assert_eq!(b, vec![2, 5, 130, 1]);
    }
}
