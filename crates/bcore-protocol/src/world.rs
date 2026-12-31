//! Player position tracking and view-distance chunk streaming.
//!
//! The play loop reads the serverbound movement packets, keeps the player's
//! position up to date and, whenever the player crosses into a new chunk,
//! streams the chunks that entered the view distance (and unloads the ones that
//! left it). Chunk columns are generated natively by [`crate::chunk`].

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::sync::atomic::{AtomicI32, Ordering};

use bcore_core::varint::encode_varint;

use crate::entity::{encode_remove_entities, TrackedEntities};
use crate::gameplay::{GameMode, TIME_DAY};
use crate::packet::{write_packet, PacketError};
use crate::world_state::{self, CachedChunk, World};

/// Serverbound: `position` — x/y/z + movement flags.
pub const SB_POSITION: i32 = 0x1e;
/// Serverbound: `position_look` — x/y/z + yaw/pitch + movement flags.
pub const SB_POSITION_LOOK: i32 = 0x1f;
/// Serverbound: `look` — yaw/pitch + movement flags.
pub const SB_LOOK: i32 = 0x20;
/// Serverbound: movement flags only.
pub const SB_MOVE_STATUS: i32 = 0x21;
/// Serverbound: `teleport_confirm`.
pub const SB_TELEPORT_CONFIRM: i32 = 0x00;
/// Serverbound: `chunk_batch_received` — the client's requested chunks/tick.
pub const SB_CHUNK_BATCH_RECEIVED: i32 = 0x0b;
/// Serverbound: `keep_alive` response.
pub const SB_KEEP_ALIVE: i32 = 0x1c;
/// Serverbound: `ping_request`.
pub const SB_PING_REQUEST: i32 = 0x26;
/// Serverbound: `player_loaded`.
pub const SB_PLAYER_LOADED: i32 = 0x2c;

/// Clientbound: `chunk_batch_finished` — carries the batch size.
pub const CB_CHUNK_BATCH_FINISHED: i32 = 0x0b;
/// Clientbound: `chunk_batch_start` — empty payload.
pub const CB_CHUNK_BATCH_START: i32 = 0x0c;
/// Clientbound: `unload_chunk` — note the z-before-x field order.
pub const CB_UNLOAD_CHUNK: i32 = 0x25;
/// Clientbound: `map_chunk`.
pub const CB_MAP_CHUNK: i32 = 0x2d;
/// Clientbound: `ping_response`.
pub const CB_PING_RESPONSE: i32 = 0x3e;
/// Clientbound: `update_view_position` — the chunk the client should centre on.
pub const CB_UPDATE_VIEW_POSITION: i32 = 0x5e;
/// Clientbound: `position` — an absolute teleport the client must confirm.
pub const CB_POSITION: i32 = 0x48;

/// View distance in chunks, matching the `viewDistance` announced at join.
pub const VIEW_DISTANCE: i32 = 32;

/// A slow client's fractional flow budget can deliver one chunk at a time.
pub const MIN_CHUNK_BATCH_SIZE: usize = 1;

// The join replay already used teleport id 1.
const FIRST_TELEPORT_ID: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Movement {
    pub position: Option<[f64; 3]>,
    pub rotation: Option<[f32; 2]>,
    pub flags: u8,
}

pub(crate) fn valid_position([x, y, z]: [f64; 3]) -> bool {
    x.abs() <= 30_000_000.0 && z.abs() <= 30_000_000.0 && y.abs() <= 20_000_000.0
}

impl Movement {
    pub(crate) fn decode(id: i32, data: &[u8]) -> Result<Option<Self>, PacketError> {
        let (xyz, look) = match id {
            SB_POSITION => (true, false),
            SB_POSITION_LOOK => (true, true),
            SB_LOOK => (false, true),
            SB_MOVE_STATUS => (false, false),
            _ => return Ok(None),
        };
        let offset = usize::from(xyz) * 24;
        if data.len() != offset + usize::from(look) * 8 + 1 {
            return Err(PacketError::Malformed("invalid movement payload size"));
        }
        let position = xyz.then(|| [read_f64(data, 0), read_f64(data, 8), read_f64(data, 16)]);
        let rotation = look.then(|| [read_f32(data, offset), read_f32(data, offset + 4)]);
        if position.is_some_and(|p| !valid_position(p))
            || rotation.is_some_and(|r| !r.into_iter().all(f32::is_finite))
        {
            return Err(PacketError::Malformed("invalid player coordinates"));
        }
        Ok(Some(Self {
            position,
            rotation,
            flags: data[data.len() - 1],
        }))
    }
}

/// A test-only override for [`default_view_distance`]; 0 means "use the default".
static VIEW_DISTANCE_OVERRIDE: AtomicI32 = AtomicI32::new(0);

/// Lower the view distance for a whole test process (integration tests use this
/// so a 41x41 chunk grid does not swamp a parallel run).
pub fn set_view_distance_for_tests(distance: i32) {
    VIEW_DISTANCE_OVERRIDE.store(distance, Ordering::Relaxed);
}

/// The effective view distance for a new [`PlayerView`].
pub fn default_view_distance() -> i32 {
    let overridden = VIEW_DISTANCE_OVERRIDE.load(Ordering::Relaxed);
    if (1..=32).contains(&overridden) {
        overridden
    } else {
        VIEW_DISTANCE
    }
}

/// Day time a fresh world starts at (vanilla's morning).
pub const DEFAULT_DAY_TIME: i64 = TIME_DAY;

/// The chunk containing a world coordinate (floor division by 16).
pub fn chunk_coord(world: f64) -> i32 {
    (world.floor() as i64 >> 4) as i32
}

/// Chunk positions within `radius` of `(cx, cz)`, ordered by distance from the
/// centre then by coordinate. Deterministic: no hash iteration.
pub fn chunks_in_view(cx: i32, cz: i32, radius: i32) -> Vec<(i32, i32)> {
    let radius = radius.max(0) as i64;
    let mut out = Vec::with_capacity(((2 * radius + 1) * (2 * radius + 1)) as usize);
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            let x = (cx as i64 + dx).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            let z = (cz as i64 + dz).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            out.push((x, z));
        }
    }
    out.sort_by_key(|&(x, z)| {
        let dx = (x as i64 - cx as i64).abs();
        let dz = (z as i64 - cz as i64).abs();
        (dx.max(dz), dx + dz, x, z)
    });
    out
}

/// Delivery bookkeeping transferred from a previous view of the same connection.
///
/// Created by [`PlayerView::into_delivery_state`]. Owns the exact entities sent
/// to that client, including entities still awaiting removal after a teleport.
#[derive(Debug)]
#[must_use = "adopt this delivery state on the same connection or retain it until disconnect"]
pub struct ChunkDeliveryState {
    loaded: BTreeSet<(i32, i32)>,
    tracked_entities: BTreeMap<(i32, i32), TrackedEntities>,
    retired_chunks: BTreeSet<(i32, i32)>,
    next_teleport_id: i32,
    pending_teleport: Option<i32>,
    player_loaded: bool,
}

/// Tracks a player's position and which chunks the client currently holds.
#[derive(Debug, Clone)]
pub struct PlayerView {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    /// The player's current gamemode (drives the `abilities` packet).
    pub game_mode: GameMode,
    /// The world's day time in ticks, as last sent by `update_time`.
    pub day_time: i64,
    /// The position `/spawn` returns to (where the player entered the world).
    pub spawn: (f64, f64, f64),
    pub(crate) terrain_epoch: u64,
    /// Chunks the client has been sent and has not been told to unload.
    loaded: BTreeSet<(i32, i32)>,
    tracked_entities: BTreeMap<(i32, i32), TrackedEntities>,
    /// A teleport clears selection immediately but still owes unload/removal packets.
    retired_chunks: BTreeSet<(i32, i32)>,
    view_distance: i32,
    /// Maximum number of map_chunk packets emitted in one batch.
    chunk_batch_size: usize,
    generation_direction: (f64, f64),
    /// Next teleport id handed to a clientbound `position` packet.
    next_teleport_id: i32,
    pending_teleport: Option<i32>,
    player_loaded: bool,
}

impl PlayerView {
    /// A view centred on the given spawn position, with no chunks loaded yet.
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self {
            x,
            y,
            z,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: true,
            game_mode: GameMode::Survival,
            day_time: DEFAULT_DAY_TIME,
            spawn: (x, y, z),
            terrain_epoch: 0,
            loaded: BTreeSet::new(),
            tracked_entities: BTreeMap::new(),
            retired_chunks: BTreeSet::new(),
            view_distance: default_view_distance(),
            chunk_batch_size: usize::MAX,
            generation_direction: (0.0, 0.0),
            next_teleport_id: FIRST_TELEPORT_ID,
            pending_teleport: None,
            player_loaded: false,
        }
    }

    /// Override the streaming radius (chunks).
    pub fn with_view_distance(mut self, view_distance: i32) -> Self {
        self.view_distance = view_distance;
        self
    }

    /// Override the number of chunks emitted per streaming batch.
    pub fn with_chunk_batch_size(mut self, chunk_batch_size: usize) -> Self {
        self.chunk_batch_size = chunk_batch_size.max(MIN_CHUNK_BATCH_SIZE);
        self
    }

    /// Set the client's requested chunks-per-tick flow-control value.
    pub fn set_chunk_batch_size(&mut self, chunk_batch_size: usize) {
        self.chunk_batch_size = chunk_batch_size.max(MIN_CHUNK_BATCH_SIZE);
    }

    /// Whether a subsequent tick still has chunk work to send.
    pub fn has_pending_chunks(&self) -> bool {
        !self.missing_chunks().is_empty()
            || !self.stale_chunks().is_empty()
            || !self.retired_chunks.is_empty()
    }

    /// The chunk the player currently occupies.
    pub fn chunk(&self) -> (i32, i32) {
        (chunk_coord(self.x), chunk_coord(self.z))
    }

    /// Chunks the client holds, in deterministic order.
    pub fn loaded_chunks(&self) -> impl Iterator<Item = &(i32, i32)> {
        self.loaded.iter()
    }

    pub(crate) fn teleport_state(&self) -> (Option<i32>, i32) {
        (self.pending_teleport, self.next_teleport_id)
    }

    pub(crate) fn expect_teleport(&mut self, id: i32) {
        self.pending_teleport = Some(id);
    }

    pub(crate) fn teleport_pending(&self) -> bool {
        self.pending_teleport.is_some()
    }

    /// Streaming follows the last tick-approved state. A local correction keeps
    /// all delivered terrain; a real teleport or respawn retires the old view.
    pub(crate) fn follow(&mut self, context: &crate::blocks::PlayerContext) {
        let [x, y, z] = context.position;
        if self.terrain_epoch != context.terrain_epoch {
            self.retired_chunks.append(&mut self.loaded);
            self.generation_direction = (0.0, 0.0);
            self.terrain_epoch = context.terrain_epoch;
        } else if self.x != x || self.z != z {
            self.generation_direction = (x - self.x, z - self.z);
        }
        (self.x, self.y, self.z) = (x, y, z);
        [self.yaw, self.pitch] = context.rotation;
        self.on_ground = context.grounded;
        self.game_mode = context.game_mode;
        self.pending_teleport = context.pending_teleport;
        self.player_loaded = context.player_loaded;
    }

    /// Consume this view to hand off its delivery state on the same connection.
    pub fn into_delivery_state(self) -> ChunkDeliveryState {
        ChunkDeliveryState {
            loaded: self.loaded,
            tracked_entities: self.tracked_entities,
            retired_chunks: self.retired_chunks,
            next_teleport_id: self.next_teleport_id,
            pending_teleport: self.pending_teleport,
            player_loaded: self.player_loaded,
        }
    }

    /// Adopt the previous view's delivery state for this same connection.
    ///
    /// The destination must have no loaded chunks, tracked entities or pending
    /// retirements, and must not have issued teleports. Its position and streaming
    /// settings determine subsequent chunk selection. Teleport IDs continue from
    /// the previous view. The caller must ensure both views serve the same client.
    ///
    /// On rejection, the destination is unchanged and `Err(state)` returns all
    /// ownership and pending removals to the caller.
    pub fn adopt_delivery_state(
        &mut self,
        state: ChunkDeliveryState,
    ) -> Result<(), ChunkDeliveryState> {
        if !self.loaded.is_empty()
            || !self.tracked_entities.is_empty()
            || !self.retired_chunks.is_empty()
            || self.next_teleport_id != FIRST_TELEPORT_ID
            || self.pending_teleport.is_some()
            || self.player_loaded
        {
            return Err(state);
        }
        self.loaded = state.loaded;
        self.tracked_entities = state.tracked_entities;
        self.retired_chunks = state.retired_chunks;
        self.next_teleport_id = state.next_teleport_id;
        self.pending_teleport = state.pending_teleport;
        self.player_loaded = state.player_loaded;
        Ok(())
    }

    /// Move a detached streaming view (replays and selection tests). Live sockets
    /// submit an intent to the gameplay owner and call `follow` after validation.
    pub fn apply_movement(&mut self, packet_id: i32, data: &[u8]) -> bool {
        let movement = match Movement::decode(packet_id, data) {
            Ok(None) => return false,
            Ok(Some(movement)) => movement,
            Err(_) => return true,
        };
        if self.pending_teleport.is_some() {
            return true;
        }
        if let Some([x, y, z]) = movement.position {
            self.generation_direction = (x - self.x, z - self.z);
            (self.x, self.y, self.z) = (x, y, z);
        }
        if let Some(rotation) = movement.rotation {
            [self.yaw, self.pitch] = rotation;
        }
        self.on_ground = movement.flags & 1 != 0;
        true
    }

    /// Chunks inside the view distance that the client does not have yet.
    pub fn missing_chunks(&self) -> Vec<(i32, i32)> {
        let (cx, cz) = self.chunk();
        chunks_in_view(cx, cz, self.view_distance)
            .into_iter()
            .filter(|pos| !self.loaded.contains(pos))
            .collect()
    }

    /// Admit one complete square ring at a time, leading towards actual motion
    /// within each ring. A finished ring means the whole area around the player is
    /// present instead of a narrow strip in front of it. Only admission priority
    /// changes: nothing outside the configured view is requested.
    pub(crate) fn generation_chunks(&self) -> Vec<(i32, i32)> {
        let mut chunks = self.missing_chunks();
        let (mx, mz) = self.generation_direction;
        let distance = mx.hypot(mz);
        if distance < 0.05 {
            return chunks;
        }
        let (cx, cz) = self.chunk();
        let (nx, nz) = (mx / distance, mz / distance);
        // Integer keys keep the comparison total, so equal distances never depend
        // on float ties. Ring dominates: ring N is fully admitted before ring N+1.
        chunks.sort_by_cached_key(|&(x, z)| {
            let dx = i64::from(x) - i64::from(cx);
            let dz = i64::from(z) - i64::from(cz);
            let ring = dx.abs().max(dz.abs());
            let forward = (dx as f64) * nx + (dz as f64) * nz;
            let lead = -((forward * 1024.0) as i64);
            (ring, lead, dx.abs() + dz.abs(), dx, dz)
        });
        chunks
    }

    /// Chunks the client holds that have left the view distance.
    pub fn stale_chunks(&self) -> Vec<(i32, i32)> {
        let (cx, cz) = self.chunk();
        self.loaded
            .iter()
            .copied()
            .filter(|&(x, z)| {
                (x as i64 - cx as i64).abs() > self.view_distance as i64
                    || (z as i64 - cz as i64).abs() > self.view_distance as i64
            })
            .collect()
    }

    /// Move the player to an absolute position and encode the clientbound
    /// `position` (0x48) packet that tells the client about it.
    ///
    /// Field order (`protocol_26_1.json`, verified against a captured join):
    /// `teleportId varint | x,y,z f64 | dx,dy,dz f64 | yaw,pitch f32 |
    /// flags u32` — the deltas are velocity, zero for a plain teleport, and the
    /// flags bitset is 0 so every field is absolute.
    pub fn teleport(&mut self, x: f64, y: f64, z: f64) -> Vec<u8> {
        self.generation_direction = (0.0, 0.0);
        self.x = x;
        self.y = y;
        self.z = z;
        // A teleport can cross an arbitrary distance. Treat the client's view as
        // empty immediately: the next stream must send the complete target view,
        // rather than relying on the old loaded set to describe client state while
        // the client is still processing the absolute position packet.
        self.retired_chunks.append(&mut self.loaded);
        let teleport_id = self.next_teleport_id;
        self.next_teleport_id = self.next_teleport_id.wrapping_add(1).max(1);
        self.expect_teleport(teleport_id);

        encode_position(teleport_id, [x, y, z], [self.yaw, self.pitch], 0.)
    }

    /// Stream the chunks that entered the view distance and unload the rest.
    ///
    /// Sends `update_view_position`, then a `chunk_batch_start` /
    /// `map_chunk`* / `chunk_batch_finished` batch, then `unload_chunk` for
    /// everything that fell out of range. Returns the number of chunks sent.
    ///
    /// Chunk blocks come from the shared [`World`], so terrain is generated once
    /// and reused for every player.
    pub fn stream_chunks<W: Write>(&mut self, out: &mut W) -> Result<usize, PacketError> {
        self.stream_chunks_from(out, world_state::shared())
    }

    /// Stream chunks sourced from a specific world (used by tests).
    pub fn stream_chunks_from<W: Write>(
        &mut self,
        out: &mut W,
        world: &World,
    ) -> Result<usize, PacketError> {
        self.stream_chunks_from_with(out, world, |_, _| {})
    }

    pub(crate) fn stream_chunks_from_with<W: Write>(
        &mut self,
        out: &mut W,
        world: &World,
        publish_delivery: impl FnMut(&Self, &BTreeSet<(i32, i32)>),
    ) -> Result<usize, PacketError> {
        let missing = self.missing_chunks();
        if world.store().is_none() {
            for &(x, z) in missing.iter().take(self.chunk_batch_size) {
                if world.cached_chunk(x, z).is_none() {
                    let _ = world.chunk_payload(x, z);
                }
            }
        } else {
            world.request_payloads(missing.iter().take(8).copied());
        }
        self.stream_ready_chunks_from_with(out, world, self.chunk_batch_size, publish_delivery)
    }

    /// Live connections maintain their own cancellable demand independently of
    /// send credit. A zero budget still publishes view changes and retirements.
    pub(crate) fn stream_ready_chunks_from_with<W: Write>(
        &mut self,
        out: &mut W,
        world: &World,
        budget: usize,
        mut publish_delivery: impl FnMut(&Self, &BTreeSet<(i32, i32)>),
    ) -> Result<usize, PacketError> {
        let missing = self.missing_chunks();
        let stale = self.stale_chunks();
        if missing.is_empty() && stale.is_empty() && self.retired_chunks.is_empty() {
            return Ok(0);
        }

        let (cx, cz) = self.chunk();
        let mut buf = Vec::new();
        let mut sent_count = 0usize;

        let mut center = Vec::new();
        encode_varint(cx, &mut center);
        encode_varint(cz, &mut center);
        write_packet(&mut buf, CB_UPDATE_VIEW_POSITION, &center);

        // Teleporting even within one chunk must remove the old identities before
        // resending the chunk and spawning those same entities again.
        for &pos in &self.retired_chunks {
            self.append_chunk_unload(&mut buf, pos);
        }

        let publication = world.read_publication();
        let batch: Vec<((i32, i32), CachedChunk)> = missing
            .iter()
            .filter_map(|&(x, z)| world.cached_chunk(x, z).map(|chunk| ((x, z), chunk)))
            .take(budget)
            .collect();

        if !batch.is_empty() {
            write_packet(&mut buf, CB_CHUNK_BATCH_START, &[]);
            for (_, chunk) in &batch {
                write_packet(&mut buf, CB_MAP_CHUNK, &chunk.payload);
            }
            sent_count = batch.len();
            let mut size = Vec::new();
            encode_varint(sent_count as i32, &mut size);
            write_packet(&mut buf, CB_CHUNK_BATCH_FINISHED, &size);
            for (_, chunk) in &batch {
                for entity in chunk.entities.iter() {
                    buf.extend_from_slice(&entity.pairing_packets()?);
                }
            }
        }

        for &pos in &stale {
            if !self.retired_chunks.contains(&pos) {
                self.append_chunk_unload(&mut buf, pos);
            }
        }

        let mut delivery = self.loaded.clone();
        for pos in self.retired_chunks.iter().chain(&stale) {
            delivery.remove(pos);
        }
        for (pos, _) in &batch {
            delivery.insert(*pos);
        }
        // Subscribe before releasing the snapshot lock. Later edits queue behind
        // these terrain bytes even if the socket is still sending its first batch.
        publish_delivery(self, &delivery);
        drop(publication);
        out.write_all(&buf)?;
        for pos in self.retired_chunks.iter().chain(&stale) {
            self.loaded.remove(pos);
            self.tracked_entities.remove(pos);
        }
        self.retired_chunks.clear();
        for (pos, chunk) in batch {
            self.loaded.insert(pos);
            if !chunk.entities.is_empty() {
                self.tracked_entities.insert(pos, chunk.entities);
            }
        }
        Ok(sent_count)
    }

    fn append_chunk_unload(&self, out: &mut Vec<u8>, (x, z): (i32, i32)) {
        if let Some(entities) = self.tracked_entities.get(&(x, z)) {
            let ids: Vec<_> = entities.iter().map(|e| e.id).collect();
            out.extend_from_slice(&encode_remove_entities(&ids));
        }
        let mut payload = Vec::with_capacity(8);
        payload.extend_from_slice(&z.to_be_bytes());
        payload.extend_from_slice(&x.to_be_bytes());
        write_packet(out, CB_UNLOAD_CHUNK, &payload);
    }
}

pub(crate) fn encode_position(
    id: i32,
    [x, y, z]: [f64; 3],
    [yaw, pitch]: [f32; 2],
    velocity_y: f64,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(61);
    encode_varint(id, &mut data);
    for value in [x, y, z, 0.0, velocity_y, 0.0] {
        data.extend_from_slice(&value.to_be_bytes());
    }
    data.extend_from_slice(&yaw.to_be_bytes());
    data.extend_from_slice(&pitch.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes());
    let mut out = Vec::new();
    write_packet(&mut out, CB_POSITION, &data);
    out
}

fn read_f64(data: &[u8], at: usize) -> f64 {
    f64::from_be_bytes(data[at..at + 8].try_into().expect("checked length"))
}

fn read_f32(data: &[u8], at: usize) -> f32 {
    f32::from_be_bytes(data[at..at + 4].try_into().expect("checked length"))
}

#[cfg(test)]
mod entity_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn move_to(view: &mut PlayerView, x: f64, z: f64) {
        let mut payload: Vec<_> = [x, view.y, z]
            .into_iter()
            .flat_map(f64::to_be_bytes)
            .collect();
        payload.push(0);
        assert!(view.apply_movement(SB_POSITION, &payload));
    }

    #[test]
    fn moving_views_keep_nearby_chunks_first_and_prefetch_within_the_actual_view() {
        let mut view = PlayerView::new(8.0, 100.0, 8.0).with_view_distance(8);
        move_to(&mut view, 9.0, 8.0);
        let chunks = view.generation_chunks();
        let ring = |(x, z): (i32, i32)| x.abs().max(z.abs());
        assert!(
            chunks.windows(2).all(|pair| ring(pair[0]) <= ring(pair[1])),
            "a whole square ring must be admitted before the next one starts"
        );
        assert!(chunks[..9].iter().all(|&(x, z)| x.abs().max(z.abs()) <= 1));
        assert_eq!(
            chunks.iter().copied().collect::<BTreeSet<_>>(),
            view.missing_chunks().into_iter().collect()
        );
        let index = |pos| chunks.iter().position(|p| *p == pos).unwrap();
        // Ring 2 is completed sideways and behind before ring 3, so the client
        // never receives a narrow strip with empty terrain beside it.
        assert!(index((2, 0)) < index((0, 2)));
        assert!(index((0, 2)) < index((-2, 0)));
        assert!(index((-2, 0)) < index((3, 0)));

        move_to(&mut view, 8.0, 7.0);
        let diagonal = view.generation_chunks();
        let index = |pos| diagonal.iter().position(|p| *p == pos).unwrap();
        assert!(index((0, -2)) < index((2, 2)));
        move_to(&mut view, f64::NAN, 7.0);
        assert_eq!(
            view.generation_chunks(),
            diagonal,
            "invalid movement must not steer admission"
        );
    }

    #[test]
    fn turning_reprioritizes_unstarted_chunks_and_teleporting_clears_motion() {
        let mut view = PlayerView::new(8.0, 100.0, 8.0).with_view_distance(8);
        move_to(&mut view, 9.0, 8.0);
        let forward = view.generation_chunks();
        let index = |chunks: &[(i32, i32)], pos| chunks.iter().position(|p| *p == pos).unwrap();
        assert!(index(&forward, (2, 0)) < index(&forward, (-2, 0)));
        move_to(&mut view, 8.0, 8.0);
        let reversed = view.generation_chunks();
        assert_ne!(forward, reversed);
        assert!(index(&reversed, (-2, 0)) < index(&reversed, (2, 0)));
        let ring = |(x, z): (i32, i32)| x.abs().max(z.abs());
        assert!(
            reversed
                .windows(2)
                .all(|pair| ring(pair[0]) <= ring(pair[1])),
            "turning must change lead order, not ring completeness"
        );
        view.teleport(-1024.5, 100.0, -512.5);
        assert_eq!(view.generation_chunks(), view.missing_chunks());
    }

    /// Preload real encoded flat chunks to test selection independently of worldgen.
    /// What these tests assert is chunk *selection*, not the blocks inside.
    fn stream(view: &mut PlayerView, out: &mut Vec<u8>) -> Result<usize, PacketError> {
        let world = World::flat_fixture(view.missing_chunks());
        view.stream_chunks_from(out, &world)
    }

    #[test]
    fn chunk_coords_floor_towards_negative_infinity() {
        assert_eq!(chunk_coord(0.0), 0);
        assert_eq!(chunk_coord(15.9), 0);
        assert_eq!(chunk_coord(16.0), 1);
        assert_eq!(chunk_coord(-0.5), -1);
        assert_eq!(chunk_coord(-16.0), -1);
        assert_eq!(chunk_coord(-16.1), -2);
        assert_eq!(chunk_coord(-3.5), -1);
    }

    #[test]
    fn view_is_a_square_ordered_closest_first_and_deterministic() {
        let view = chunks_in_view(0, -1, 2);
        assert_eq!(view.len(), 25);
        assert_eq!(view[0], (0, -1), "centre first");
        assert_eq!(chunks_in_view(0, -1, 2), view, "deterministic ordering");
        // Ring 1 (8 chunks) precedes ring 2 (16 chunks).
        for pos in &view[1..9] {
            assert_eq!((pos.0 - 0).abs().max((pos.1 + 1).abs()), 1);
        }
        for pos in &view[9..] {
            assert_eq!((pos.0 - 0).abs().max((pos.1 + 1).abs()), 2);
        }
    }

    #[test]
    fn position_packet_updates_the_tracked_chunk() {
        let mut view = PlayerView::new(10.5, -60.0, -3.5);
        assert_eq!(view.chunk(), (0, -1));
        let mut data = Vec::new();
        data.extend_from_slice(&40.0f64.to_be_bytes());
        data.extend_from_slice(&(-60.0f64).to_be_bytes());
        data.extend_from_slice(&(-3.5f64).to_be_bytes());
        data.push(0x01); // onGround
        assert!(view.apply_movement(SB_POSITION, &data));
        assert_eq!(view.x, 40.0);
        assert!(view.on_ground);
        assert_eq!(view.chunk(), (2, -1));
    }

    #[test]
    fn position_look_updates_rotation_too() {
        let mut view = PlayerView::new(0.0, 0.0, 0.0);
        let mut data = Vec::new();
        data.extend_from_slice(&1.0f64.to_be_bytes());
        data.extend_from_slice(&2.0f64.to_be_bytes());
        data.extend_from_slice(&3.0f64.to_be_bytes());
        data.extend_from_slice(&90.0f32.to_be_bytes());
        data.extend_from_slice(&(-12.5f32).to_be_bytes());
        data.push(0x00);
        assert!(view.apply_movement(SB_POSITION_LOOK, &data));
        assert_eq!((view.x, view.y, view.z), (1.0, 2.0, 3.0));
        assert_eq!(view.yaw, 90.0);
        assert_eq!(view.pitch, -12.5);
        assert!(!view.on_ground);
    }

    #[test]
    fn look_only_changes_rotation() {
        let mut view = PlayerView::new(5.0, 6.0, 7.0);
        let mut data = Vec::new();
        data.extend_from_slice(&45.0f32.to_be_bytes());
        data.extend_from_slice(&10.0f32.to_be_bytes());
        data.push(0x01);
        assert!(view.apply_movement(SB_LOOK, &data));
        assert_eq!((view.x, view.y, view.z), (5.0, 6.0, 7.0));
        assert_eq!(view.yaw, 45.0);
    }

    #[test]
    fn non_movement_packets_and_short_payloads_are_safe() {
        let mut view = PlayerView::new(1.0, 2.0, 3.0);
        assert!(!view.apply_movement(SB_KEEP_ALIVE, &[0; 8]));
        // Truncated position: accepted as a movement packet but ignored.
        assert!(view.apply_movement(SB_POSITION, &[0, 1, 2]));
        assert_eq!((view.x, view.y, view.z), (1.0, 2.0, 3.0));
    }

    #[test]
    fn streaming_sends_the_full_view_then_nothing_until_the_player_moves() {
        let mut view = PlayerView::new(10.5, -60.0, -3.5);
        let mut out = Vec::new();
        let want = (2 * VIEW_DISTANCE + 1).pow(2) as usize;
        assert_eq!(stream(&mut view, &mut out).expect("stream"), want);
        assert!(!out.is_empty());
        // Idempotent while the player stays put.
        let mut again = Vec::new();
        assert_eq!(stream(&mut view, &mut again).expect("stream"), 0);
        assert!(again.is_empty());
    }

    #[test]
    fn crossing_a_chunk_border_streams_only_the_new_column() {
        let mut view = PlayerView::new(10.5, -60.0, -3.5);
        stream(&mut view, &mut Vec::new()).expect("initial");
        assert_eq!(view.chunk(), (0, -1));

        // Step east into chunk (1, -1): one new 5-chunk column, one stale column.
        let mut data = Vec::new();
        data.extend_from_slice(&26.5f64.to_be_bytes());
        data.extend_from_slice(&(-60.0f64).to_be_bytes());
        data.extend_from_slice(&(-3.5f64).to_be_bytes());
        data.push(0x01);
        view.apply_movement(SB_POSITION, &data);
        assert_eq!(view.chunk(), (1, -1));
        let ring = (2 * VIEW_DISTANCE + 1) as usize;
        assert_eq!(view.missing_chunks().len(), ring);
        assert_eq!(view.stale_chunks().len(), ring);

        let mut out = Vec::new();
        assert_eq!(stream(&mut view, &mut out).expect("stream"), ring);
        // The view is still exactly (2*d+1)^2 chunks after the shift.
        assert_eq!(view.loaded_chunks().count(), ring * ring);
        assert!(view.missing_chunks().is_empty());
        assert!(view.stale_chunks().is_empty());
    }

    #[test]
    fn long_jump_can_be_streamed_in_bounded_batches() {
        let mut view = PlayerView::new(0.0, 0.0, 0.0).with_chunk_batch_size(64);
        let world = World::flat_fixture(view.missing_chunks());
        let mut out = Vec::new();
        assert_eq!(
            view.stream_chunks_from(&mut out, &world).expect("initial"),
            64
        );
        assert!(view.has_pending_chunks());
        let mut total = 64;
        while view.has_pending_chunks() {
            out.clear();
            let sent = view
                .stream_chunks_from(&mut out, &world)
                .expect("next batch");
            assert!(sent <= 64);
            total += sent;
        }
        assert_eq!(
            total,
            ((2 * VIEW_DISTANCE + 1) * (2 * VIEW_DISTANCE + 1)) as usize
        );
        assert_eq!(view.loaded_chunks().count(), total);
    }

    #[test]
    fn adopting_the_join_batch_avoids_resending_it() {
        let mut previous = PlayerView::new(10.5, -60.0, -3.5).with_view_distance(1);
        let mut delivered = Vec::new();
        assert_eq!(
            stream(&mut previous, &mut delivered).expect("join batch"),
            9
        );
        assert!(!delivered.is_empty());

        let mut view = PlayerView::new(10.5, -60.0, -3.5).with_view_distance(1);
        view.adopt_delivery_state(previous.into_delivery_state())
            .expect("empty destination");
        assert_eq!(view.loaded_chunks().count(), 9);
        let mut out = Vec::new();
        assert_eq!(stream(&mut view, &mut out).expect("stream"), 0);
        assert!(out.is_empty());
    }

    #[test]
    fn a_long_jump_replaces_the_whole_view() {
        let mut view = PlayerView::new(10.5, -60.0, -3.5);
        stream(&mut view, &mut Vec::new()).expect("initial");
        let mut data = Vec::new();
        // Jump far enough that no chunk of the new view overlaps the old one
        // (> 2 * VIEW_DISTANCE chunks away).
        data.extend_from_slice(&2000.0f64.to_be_bytes());
        data.extend_from_slice(&(-60.0f64).to_be_bytes());
        data.extend_from_slice(&2000.0f64.to_be_bytes());
        data.push(0x01);
        view.apply_movement(SB_POSITION, &data);
        let want = (2 * VIEW_DISTANCE + 1).pow(2) as usize;
        assert_eq!(view.missing_chunks().len(), want);
        assert_eq!(view.stale_chunks().len(), want);
        let mut out = Vec::new();
        assert_eq!(stream(&mut view, &mut out).expect("stream"), want);
        assert_eq!(view.loaded_chunks().count(), want);
    }

    #[test]
    fn teleport_moves_the_player_and_encodes_an_absolute_position_packet() {
        let mut view = PlayerView::new(10.5, -60.0, -3.5);
        view.yaw = 90.0;
        view.pitch = -12.5;
        let frame = view.teleport(100.5, -60.0, 200.5);
        assert_eq!((view.x, view.y, view.z), (100.5, -60.0, 200.5));
        assert_eq!(view.chunk(), (6, 12));

        // Framing: length varint, packet id, then the payload.
        let (len, n) = bcore_core::varint::decode_varint(&frame).expect("length");
        assert_eq!(frame.len(), n + len as usize);
        let (id, m) = bcore_core::varint::decode_varint(&frame[n..]).expect("id");
        assert_eq!(id, CB_POSITION);
        let body = &frame[n + m..];

        let mut want = Vec::new();
        encode_varint(2, &mut want); // first teleport id after the join's 1
        for value in [100.5f64, -60.0, 200.5, 0.0, 0.0, 0.0] {
            want.extend_from_slice(&value.to_be_bytes());
        }
        want.extend_from_slice(&90.0f32.to_be_bytes());
        want.extend_from_slice(&(-12.5f32).to_be_bytes());
        want.extend_from_slice(&0u32.to_be_bytes());
        assert_eq!(body, &want[..]);
        // Same length as the 61-byte `position` payload vanilla sends at join.
        assert_eq!(body.len(), 61);
    }

    #[test]
    fn teleport_ids_increase_so_the_client_can_confirm_each_one() {
        let mut view = PlayerView::new(0.0, 0.0, 0.0);
        let first = view.teleport(1.0, 2.0, 3.0);
        let second = view.teleport(4.0, 5.0, 6.0);
        let id_of = |frame: &[u8]| frame[2]; // len, packet id, teleport id
        assert_eq!(id_of(&first), 2);
        assert_eq!(id_of(&second), 3);
    }

    #[test]
    fn teleporting_out_of_range_resets_the_loaded_view() {
        let mut view = PlayerView::new(10.5, -60.0, -3.5);
        stream(&mut view, &mut Vec::new()).expect("initial");
        view.teleport(5000.0, -60.0, 5000.0);
        let want = (2 * VIEW_DISTANCE + 1).pow(2) as usize;
        assert_eq!(view.missing_chunks().len(), want);
        assert!(view.stale_chunks().is_empty());
    }

    #[test]
    fn a_new_view_starts_in_survival_at_daytime_and_remembers_its_spawn() {
        let view = PlayerView::new(10.5, -60.0, -3.5);
        assert_eq!(view.game_mode, GameMode::Survival);
        assert_eq!(view.day_time, TIME_DAY);
        assert_eq!(view.spawn, (10.5, -60.0, -3.5));
        // Moving does not move the spawn point.
        let mut view = view;
        view.teleport(500.0, 0.0, 500.0);
        assert_eq!(view.spawn, (10.5, -60.0, -3.5));
    }
}
