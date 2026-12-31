//! Short-lived item entities. Worldgen never allocates a drop or advances its RNG.
use std::collections::{BTreeMap, BTreeSet};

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
use bcore_worldgen::loot::ItemStack;

const ITEM_LIFETIME: i16 = 6000;
const DROP_LIMIT: usize = 1024;
const MAX_PICKUP_DISTANCE: f64 = 1.0;

#[derive(Default)]
pub(super) struct Drops(Vec<Drop>);

struct Drop {
    entity: ItemEntity,
    stack: ItemStack,
    motion: [f64; 3],
    delay: u8,
    viewers: BTreeSet<PlayerId>,
}

impl Drop {
    fn new(position: Position, motion: [f64; 3], stack: ItemStack, delay: u8) -> Self {
        Self {
            entity: ItemEntity::new(entity::next_runtime_id(), position),
            stack,
            motion,
            delay,
            viewers: BTreeSet::new(),
        }
    }

    fn body(&self) -> Aabb {
        let p = self.entity.position;
        Aabb::at([p.x, p.y, p.z], 0.25, 0.25)
    }

    fn metadata(&self) -> Vec<u8> {
        let mut value = Vec::new();
        stack::write(&mut value, Some(&self.stack));
        entity::encode_entity_metadata(
            self.entity.id,
            &[MetadataEntry {
                index: 8,
                type_id: 7,
                value,
            }],
        )
    }

    fn pairing(&self) -> Vec<u8> {
        let id = self.entity.id;
        let mut uuid = (id as u128).to_be_bytes();
        uuid[6] = 0x80;
        uuid[8] = 0x80;
        let mut bytes =
            entity::encode_spawn_entity(id, uuid, self.entity.entity_type, self.entity.position);
        bytes.extend(self.metadata());
        bytes
    }

    fn tick_motion(&mut self, updates: &PublishedBlocks<'_>) -> Option<bool> {
        let mut desired = self.motion;
        desired[1] -= 0.04;
        let movement = collision::sweep(
            updates.version(),
            |p| updates.loaded_block(p),
            self.body(),
            desired,
        )?;
        let p = &mut self.entity.position;
        p.x += movement.delta[0];
        p.y += movement.delta[1];
        p.z += movement.delta[2];
        for (axis, v) in desired.into_iter().enumerate() {
            self.motion[axis] = if (movement.delta[axis] - v).abs() > 1.0e-7 {
                0.0
            } else if axis != 1 && movement.grounded {
                v * 0.98 * 0.6
            } else {
                v * 0.98
            };
            if self.motion[axis].abs() < 1.0e-5 {
                self.motion[axis] = 0.0;
            }
        }
        Some(movement.grounded)
    }

    fn tick(
        &mut self,
        server: &ServerState,
        updates: &PublishedBlocks<'_>,
        players: &[(PlayerHandle, PlayerContext)],
        inventories: &mut BTreeMap<PlayerId, Inventory>,
    ) -> bool {
        let before = self.entity.position;
        let grounded = self.tick_motion(updates).unwrap_or(false);
        let p = self.entity.position;
        let id = self.entity.id;
        self.entity.age += 1;
        self.delay = self.delay.saturating_sub(1);
        let pos = BlockPos::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        let expired =
            self.entity.age >= ITEM_LIFETIME || p.y < f64::from(crate::chunk::MIN_Y) - 64.;
        let mut visible = BTreeSet::new();
        let mut pairing = None;
        let mut movement = None;
        for (player, ctx) in players {
            if expired || !ctx.has_chunk(pos) || player.is_kicked() {
                continue;
            }
            visible.insert(player.id);
            if !self.viewers.contains(&player.id) {
                player
                    .outbox
                    .push(pairing.get_or_insert_with(|| self.pairing()));
            } else if before != p {
                player.outbox.push(movement.get_or_insert_with(|| {
                    entity::encode_entity_teleport(id, p, 0., 0., grounded)
                }));
            }
        }
        for &old in self.viewers.difference(&visible) {
            server.send_to(old, &entity::encode_remove_entities(&[id]));
        }
        self.viewers = visible;
        if expired {
            return false;
        }
        if self.delay != 0 || self.viewers.is_empty() {
            return true;
        }

        // BTreeMap player order is the tie-break for simultaneous pickup.
        for (player, ctx) in players {
            if !self.viewers.contains(&player.id)
                || !ctx.ready()
                || ctx.game_mode == GameMode::Spectator
                || !ctx
                    .body()
                    .inflated(MAX_PICKUP_DISTANCE, 0.5)
                    .intersects(self.body())
                || !server.has_player(player)
            {
                continue;
            }
            let inventory = inventories.entry(player.id).or_default();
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
            for &viewer in &self.viewers {
                server.send_to(viewer, &update);
            }
            if self.stack.is_empty() {
                return false;
            }
        }
        true
    }
}

impl Drops {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn has_room(&self) -> bool {
        self.0.len() < DROP_LIMIT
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
        self.0.push(Drop::new(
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

    pub fn mined(&mut self, pos: BlockPos, item: u32) {
        let position = Position {
            x: pos.x as f64 + 0.5,
            y: pos.y as f64 + 0.375,
            z: pos.z as f64 + 0.5,
        };
        self.0.push(Drop::new(
            position,
            [0., 0.2, 0.],
            stack::plain(item, 1).expect("validated mining binding"),
            10,
        ));
    }

    pub fn on_death(&mut self, [x, y, z]: [f64; 3], stack: ItemStack) -> bool {
        if !self.has_room() {
            return false;
        }
        let mut item = Drop::new(Position { x, y: y + 1.3, z }, [0., 0.2, 0.], stack, 40);
        // Local scatter uses the runtime entity ID. No generation RNG is consumed.
        let direction = f64::from(item.entity.id) * 2.399963229728653;
        item.motion[0] = 0.18 * direction.cos();
        item.motion[2] = 0.18 * direction.sin();
        self.0.push(item);
        true
    }

    pub fn tick(
        &mut self,
        server: &ServerState,
        updates: &PublishedBlocks<'_>,
        inventories: &mut BTreeMap<PlayerId, Inventory>,
    ) {
        if self.0.is_empty() {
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
        self.0
            .retain_mut(|drop| drop.tick(server, updates, &players, inventories));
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
        assert_eq!(drops.0.len(), DROP_LIMIT);
        assert_eq!(drops.0.last().unwrap().stack.count(), 7);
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
        drops.0[0].entity.age = ITEM_LIFETIME - 1;
        {
            let updates = world.blocks();
            drops.tick(&server, &updates, &mut BTreeMap::new());
        }
        assert!(drops.is_empty());
        assert!(world.generation_progress(0, 0).unwrap().is_none());
    }
}
