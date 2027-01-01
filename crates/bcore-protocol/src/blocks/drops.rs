//! Tick-owned item entities. Worldgen never allocates a drop or advances its RNG.
mod damage;
mod merging;
mod motion;
#[cfg(test)]
mod native;
mod persistence;
mod scatter;
pub(super) use motion::ItemSurface;
pub(crate) use persistence::DropSnapshot;
use std::collections::BTreeMap;

use super::{
    collision::{self, Aabb},
    inventory::Inventory,
    stack, PlayerContext,
};
use crate::entity::{self, ItemEntity, MetadataEntry, Position};
use crate::gameplay::GameMode;
use crate::shared::{PlayerHandle, PlayerId, ServerState};
use crate::world_state::PublishedBlocks;
use bcore_core::BlockPos;
use bcore_worldgen::loot::{ItemStack, LegacyRandom};

const ITEM_LIFETIME: i16 = 6000;
const DROP_LIMIT: usize = 1024;
const MAX_PICKUP_DISTANCE: f64 = 1.0;
const VOID_Y: f64 = (crate::chunk::MIN_Y - 64) as f64;

#[derive(Default)]
pub(super) struct Drops {
    items: Vec<Drop>,
    scatter: scatter::Scatter,
    // Ownership changes must be saved with the related inventory or column.
    changed: bool,
    elapsed: u16,
}

struct Drop {
    entity: ItemEntity,
    uuid: [u8; 16],
    stack: ItemStack,
    motion: [f64; 3],
    delay: u8,
    grounded: bool,
    fall: f64,
    condition: damage::Condition,
    burning: bool,
    first_tick: bool,
    last_move: Option<damage::Path>,
    snow_drag: bool,
    sounds: damage::Sounds,
    sound_random: LegacyRandom,
    ticks: u32,
    waiting_for_chunk: bool,
    viewers: BTreeMap<PlayerId, u64>,
}

#[derive(Clone, Copy)]
struct Previous {
    position: Position,
    grounded: bool,
    count: i32,
    condition: damage::Condition,
    burning: bool,
}

impl Drop {
    fn new(position: Position, motion: [f64; 3], stack: ItemStack, delay: u8) -> Self {
        Self::with_uuid(crate::shared::new_uuid(), position, motion, stack, delay)
    }

    fn with_uuid(
        uuid: [u8; 16],
        position: Position,
        motion: [f64; 3],
        stack: ItemStack,
        delay: u8,
    ) -> Self {
        Self {
            entity: ItemEntity::new(entity::next_runtime_id(), position),
            uuid,
            stack,
            motion,
            delay,
            grounded: false,
            fall: 0.,
            condition: damage::Condition::default(),
            burning: false,
            first_tick: true,
            last_move: None,
            snow_drag: false,
            sounds: damage::Sounds::default(),
            sound_random: LegacyRandom::new(u128::from_be_bytes(uuid) as i64),
            ticks: 0,
            waiting_for_chunk: false,
            viewers: BTreeMap::new(),
        }
    }

    fn body(&self) -> Aabb {
        Self::bounds(self.entity.position)
    }

    fn bounds(p: Position) -> Aabb {
        Aabb::at([p.x, p.y, p.z], 0.25, 0.25)
    }

    fn metadata(&self) -> Vec<u8> {
        self.metadata_changes(self.burning, self.condition.frozen != 0, true)
    }

    fn metadata_changes(&self, flags: bool, frozen: bool, stack: bool) -> Vec<u8> {
        let mut entries = Vec::new();
        if flags {
            entries.push(MetadataEntry {
                index: 0,
                type_id: 0,
                value: vec![u8::from(self.burning)],
            });
        }
        if frozen {
            let mut value = Vec::new();
            bcore_core::varint::encode_varint(self.condition.frozen.into(), &mut value);
            entries.push(MetadataEntry {
                index: 7,
                type_id: 1,
                value,
            });
        }
        if stack {
            let mut value = Vec::new();
            stack::write(&mut value, Some(&self.stack));
            entries.push(MetadataEntry {
                index: 8,
                type_id: 7,
                value,
            });
        }
        entity::encode_entity_metadata(self.entity.id, &entries)
    }

    fn pairing(&self) -> Vec<u8> {
        let id = self.entity.id;
        let mut bytes = entity::encode_spawn_entity_moving(
            id,
            self.uuid,
            self.entity.entity_type,
            self.entity.position,
            self.motion,
            [0.; 2],
            0.,
        );
        bytes.extend(self.metadata());
        bytes
    }

    fn alive(&self) -> bool {
        self.condition.health > 0
            && !self.stack.is_empty()
            && self.entity.age < ITEM_LIFETIME
            && self.entity.position.y >= VOID_Y
    }

    fn track(
        &mut self,
        server: &ServerState,
        players: &[(PlayerHandle, PlayerContext)],
        before: Previous,
    ) {
        let p = self.entity.position;
        let id = self.entity.id;
        let pos = motion::cell(p);
        let mut visible = BTreeMap::new();
        let mut pairing = None;
        let mut movement = None;
        let mut velocity = None;
        let mut metadata = None;
        let flags = self.burning != before.burning;
        let frozen = self.condition.frozen != before.condition.frozen;
        let stack = self.stack.count() != before.count;
        let mut removal = None;
        for (player, ctx) in players {
            if !self.alive() || !ctx.has_chunk(pos) || player.is_kicked() {
                continue;
            }
            visible.insert(player.id, ctx.terrain_epoch);
            let last = self.viewers.get(&player.id);
            if last != Some(&ctx.terrain_epoch) {
                if last.is_some() {
                    player
                        .outbox
                        .push(removal.get_or_insert_with(|| entity::encode_remove_entities(&[id])));
                }
                player
                    .outbox
                    .push(pairing.get_or_insert_with(|| self.pairing()));
                continue;
            }
            if before.position != p || before.grounded != self.grounded {
                player.outbox.push(movement.get_or_insert_with(|| {
                    entity::encode_entity_teleport_moving(id, p, self.motion, 0., 0., self.grounded)
                }));
            }
            if flags || frozen || stack {
                player.outbox.push(
                    metadata.get_or_insert_with(|| self.metadata_changes(flags, frozen, stack)),
                );
            }
            if self.condition.health != before.condition.health {
                player.outbox.push(
                    velocity.get_or_insert_with(|| entity::encode_entity_motion(id, self.motion)),
                );
            }
        }
        for &old in self.viewers.keys() {
            if !visible.contains_key(&old) {
                server.send_to(
                    old,
                    removal.get_or_insert_with(|| entity::encode_remove_entities(&[id])),
                );
            }
        }
        self.viewers = visible;
    }

    fn pickup(
        &mut self,
        server: &ServerState,
        players: &[(PlayerHandle, PlayerContext)],
        inventories: &mut BTreeMap<PlayerId, Inventory>,
    ) {
        if !self.alive() || self.delay != 0 || self.viewers.is_empty() {
            return;
        }
        let id = self.entity.id;
        // BTreeMap player order is the tie-break for simultaneous pickup.
        for (player, ctx) in players {
            if !self.viewers.contains_key(&player.id)
                || !ctx.ready()
                || ctx.game_mode == GameMode::Spectator
                || !ctx
                    .body()
                    .inflated(MAX_PICKUP_DISTANCE, 0.5)
                    .intersects_entity(self.body())
                || !server.has_player(player)
            {
                continue;
            }
            let inventory = inventories.entry(player.id).or_insert_with(|| {
                player
                    .first_inventory
                    .as_ref()
                    .map_or_else(Inventory::default, |saved| saved.adopt())
            });
            let taken = inventory.insert(self.stack.clone());
            if taken == 0 {
                continue;
            }
            self.stack = self.stack.with_count(self.stack.count() - i32::from(taken));
            // Each connection currently has a local player entity ID. Only
            // that connection can correctly animate its own pickup.
            player.outbox.push(&entity::encode_take_item(
                id,
                crate::join::PLAY_LOGIN_ENTITY_ID,
                taken,
            ));
            inventory.sync_player_slots(player);
            let update = if self.stack.is_empty() {
                entity::encode_remove_entities(&[id])
            } else {
                self.metadata()
            };
            for &viewer in self.viewers.keys() {
                server.send_to(viewer, &update);
            }
            if self.stack.is_empty() {
                break;
            }
        }
    }
}

impl Drops {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn has_room(&self) -> bool {
        self.items.len() < DROP_LIMIT
    }

    fn add(&mut self, item: Drop) {
        assert!(
            self.has_room(),
            "reserve space before publishing a dropped item"
        );
        self.items.push(item);
        self.changed = true;
    }

    pub fn can_throw(&self, context: &PlayerContext, updates: &PublishedBlocks<'_>) -> bool {
        let [x, y, z] = context.position;
        let pos = BlockPos::new(
            x.floor() as i32,
            (y + context.eye_height() - 0.3).floor() as i32,
            z.floor() as i32,
        );
        context.ready()
            && context.game_mode != GameMode::Spectator
            && self.has_room()
            && super::in_world(pos)
            && context.has_chunk(pos)
            && updates.loaded_block(pos).is_some()
    }

    /// On an explicit close, return as much as fits before throwing the excess.
    /// A missing column or a full drop queue leaves the remainder on the cursor.
    pub fn drop_remainder(
        &mut self,
        inv: &mut Inventory,
        context: &PlayerContext,
        server: &ServerState,
    ) {
        if self.can_throw(context, &server.world().blocks()) {
            if let Some(stack) = inv.take_cursor() {
                self.throw(context, stack);
            }
        }
    }

    pub fn throw(&mut self, context: &PlayerContext, stack: ItemStack) {
        let [x, y, z] = context.position;
        let [yaw, pitch] = context.rotation.map(|angle| f64::from(angle).to_radians());
        let motion = [
            -yaw.sin() * pitch.cos() * 0.3,
            -pitch.sin() * 0.3 + 0.1,
            yaw.cos() * pitch.cos() * 0.3,
        ];
        self.add(Drop::new(
            Position {
                x,
                y: y + context.eye_height() - 0.3,
                z,
            },
            motion,
            stack,
            40,
        ));
    }

    pub fn on_death(&mut self, [x, y, z]: [f64; 3], stack: ItemStack) -> bool {
        if y + 1.3 < VOID_Y {
            return true;
        }
        if !self.has_room() {
            return false;
        }
        let mut item = Drop::new(
            Position {
                x,
                y: (y + 1.3).min(20_000_000.),
                z,
            },
            [0., 0.2, 0.],
            stack,
            40,
        );
        // Local scatter uses the runtime entity ID. No generation RNG is consumed.
        let direction = f64::from(item.entity.id) * 2.399963229728653;
        item.motion[0] = 0.18 * direction.cos();
        item.motion[2] = 0.18 * direction.sin();
        self.add(item);
        true
    }

    pub fn tick(
        &mut self,
        server: &ServerState,
        updates: &PublishedBlocks<'_>,
        inventories: &mut BTreeMap<PlayerId, Inventory>,
    ) {
        if self.items.is_empty() {
            return;
        }
        // A saved item waits for its column to be published. A restart must
        // neither generate terrain nor consume lifetime in an unopened area.
        let mut active = false;
        for item in &mut self.items {
            if item.waiting_for_chunk
                && updates.has_column(motion::cell(item.entity.position).chunk())
            {
                item.waiting_for_chunk = false;
            }
            active |= !item.waiting_for_chunk;
        }
        if !active {
            return;
        }
        let players: Vec<_> = server
            .players()
            .into_iter()
            .map(|p| {
                let ctx = p.context();
                (p, ctx)
            })
            .collect();
        self.elapsed = self.elapsed.saturating_add(1);
        let before: Vec<_> = self
            .items
            .iter()
            .map(|item| Previous {
                position: item.entity.position,
                grounded: item.grounded,
                count: item.stack.count(),
                condition: item.condition,
                burning: item.burning,
            })
            .collect();
        // A later entity observes the result of earlier merges in the same tick.
        for i in 0..self.items.len() {
            self.tick_one(i, updates.version(), |pos| updates.loaded_block(pos));
        }
        for (item, previous) in self.items.iter_mut().zip(before) {
            if item.waiting_for_chunk {
                continue;
            }
            item.play_sounds(&players);
            item.track(server, &players, previous);
            item.pickup(server, &players, inventories);
            self.changed |= !item.alive()
                || item.stack.count() != previous.count
                || item.condition.health != previous.condition.health
                || (item.condition.fire > 0) != (previous.condition.fire > 0)
                || (item.condition.frozen > 0) != (previous.condition.frozen > 0);
        }
        self.items.retain(Drop::alive);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::read_frame;
    use crate::protocol::ProtocolVersion;
    use crate::protocol_26_3::{
        gameplay_tests::sample, translate_outbound_play_packet_26_2_to_26_3,
    };
    use std::io::Cursor;

    #[test]
    fn item_encoders_match_independent_java_packets() {
        let stack = stack::plain(127, 7).unwrap();
        let p = Position {
            x: -0.5,
            y: 65.25,
            z: 2.5,
        };
        let mut drop = Drop::new(p, [0.; 3], stack, 10);
        drop.entity.id = 513;
        let id = 513;
        for (frame, name) in [
            (
                entity::encode_spawn_entity(
                    id,
                    (id as u128).to_be_bytes(),
                    drop.entity.entity_type,
                    p,
                ),
                "spawn",
            ),
            (drop.metadata(), "item_metadata"),
            (
                entity::encode_entity_teleport(id, p, 0., 0., true),
                "teleport",
            ),
            (entity::encode_take_item(id, 392, 7), "pickup"),
            (entity::encode_remove_entities(&[id]), "remove"),
        ] {
            let (pid, body) = read_frame(&mut Cursor::new(frame)).unwrap();
            assert_eq!(body, sample(ProtocolVersion::V26_2, name));
            let (_, mapped) = translate_outbound_play_packet_26_2_to_26_3(pid, &body).unwrap();
            assert_eq!(mapped, sample(ProtocolVersion::V26_3, name));
        }
    }

    #[test]
    fn death_at_entity_limit_keeps_every_unpublished_stack_including_the_cursor() {
        use crate::blocks::packets::{Click, ClickKind};
        let mut drops = Drops::default();
        for _ in 1..DROP_LIMIT {
            drops.mined(BlockPos::new(1, 65, 1), 1);
        }
        let mut inv = Inventory::default();
        for (slot, count) in [(0, 3), (1, 7), (40, 9)] {
            inv.set(slot, stack::plain(1, count));
        }
        inv.click(
            Click {
                window: 0,
                state: 1,
                slot: 36,
                button: 0,
                kind: ClickKind::Pickup,
            },
            GameMode::Survival,
            false,
        );
        assert_eq!(inv.get(0), None);
        inv.drop_on_death(|stack| drops.on_death([1., 65., 1.], stack));
        assert_eq!(drops.items.len(), DROP_LIMIT);
        assert_eq!(drops.items.last().unwrap().stack.count(), 7);
        assert_eq!(inv.clear(None, 0), 12);
        assert_eq!(inv.get(40).unwrap().count(), 9);
        inv.close();
        assert_eq!(inv.get(40).unwrap().count(), 12);
        assert_eq!(inv.clear(None, 0), 12);
    }

    #[test]
    fn lifetime_expires_even_without_a_viewer_and_never_loads_a_chunk() {
        let server = ServerState::default();
        let world = server.world();
        let mut drops = Drops::default();
        drops.mined(BlockPos::new(1, 65, 1), 1);
        drops.items[0].entity.age = ITEM_LIFETIME - 1;
        {
            let updates = world.blocks();
            drops.tick(&server, &updates, &mut BTreeMap::new());
        }
        assert!(drops.is_empty());
        assert!(world.generation_progress(0, 0).unwrap().is_none());
    }
}
