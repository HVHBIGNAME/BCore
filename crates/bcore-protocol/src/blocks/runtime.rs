//! Tick-owned inventories, ordered edits, viewer publication and coalesced acknowledgements.
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use bcore_core::BlockPos;
use bcore_worldgen::generation::LevelBlockEdit;

use super::inventory::Inventory;
use super::saving::{SaveCompletion, SaveJob, SaveWorker};
use super::{bindings, packets, PlayerContext};
use super::{drops::Drops, mining::Mining};
use crate::gameplay::GameMode;
use crate::shared::{PlayerHandle, PlayerId, ServerState};
use crate::world_state::{WorldError, WorldMutationOwner, WorldUpdates};

pub(crate) struct BlockOwner {
    pub(super) owner: WorldMutationOwner,
    pub(super) inventories: BTreeMap<PlayerId, Inventory>,
    pub(super) mining: BTreeMap<PlayerId, Mining>,
    pub(super) drops: Drops,
    acks: BTreeMap<PlayerId, i32>,
    light_updates: BTreeSet<bcore_core::ChunkPos>,
    deferred: Option<super::queue::QueuedBlock>,
    saver: SaveWorker,
}

impl BlockOwner {
    pub(crate) fn new(server: &ServerState) -> Result<Self, WorldError> {
        Ok(Self {
            owner: server.world().bind_mutations()?,
            inventories: BTreeMap::new(),
            mining: BTreeMap::new(),
            drops: Drops::default(),
            acks: BTreeMap::new(),
            light_updates: BTreeSet::new(),
            deferred: None,
            saver: SaveWorker::new(server.world().store().cloned())?,
        })
    }

    pub(crate) fn tick(&mut self, server: &ServerState) -> Result<(), WorldError> {
        if let Some(done) = self.saver.poll()? {
            self.saved(server, done)?;
        }
        self.inventories
            .retain(|id, _| server.player(*id).is_some());
        self.drain_actions(server)?;
        if !self.mining.is_empty() || !self.drops.is_empty() {
            let blocks = server.world().blocks();
            self.tick_mining(server, &blocks);
            self.drops.tick(server, &blocks, &mut self.inventories);
        }
        Ok(())
    }

    fn drain_actions(&mut self, server: &ServerState) -> Result<(), WorldError> {
        let world = server.world();
        let mut updates = None;
        let started = Instant::now();
        for index in 0..super::queue::MAX_PENDING_ACTIONS {
            if index != 0 && started.elapsed() >= Duration::from_millis(10) {
                break;
            }
            let Some(work) = self.deferred.take().or_else(|| server.blocks.pop()) else {
                break;
            };
            let outcome = if server.is_shutting_down()
                || work.player.is_kicked()
                || !server.has_player(&work.player)
            {
                Err(WorldError::Mutation("inactive gameplay connection"))
            } else if matches!(
                work.packet,
                packets::BlockPacket::Place { .. }
                    | packets::BlockPacket::Action { action: 0..=2, .. }
            ) {
                if updates.is_none() {
                    updates = world.try_updates(&self.owner)?;
                }
                let Some(batch) = &mut updates else {
                    self.deferred = Some(work);
                    break;
                };
                self.edit(server, batch, &work.player, &work.context, work.packet)
            } else {
                self.apply(server, &work.player, &work.context, work.packet);
                Ok(())
            };
            let _ = work.reply.send(outcome);
        }
        if let Some(batch) = &updates {
            self.flush_light(server, batch);
        }
        if !self.saver.active() {
            if !world.has_dirty_chunks() {
                self.flush_acks(server);
            } else {
                if updates.is_none() {
                    updates = world.try_updates(&self.owner)?;
                }
                let Some(batch) = updates else { return Ok(()) };
                self.saver.start(SaveJob {
                    batch: batch.dirty_snapshot()?,
                    acks: std::mem::take(&mut self.acks),
                })?;
            }
        }
        Ok(())
    }

    pub(crate) fn finish(&mut self, server: &ServerState) -> Result<(), WorldError> {
        if let Some(done) = self.saver.finish()? {
            self.saved(server, done)?;
        }
        server.world().flush_dirty_chunks(&self.owner)?;
        self.flush_acks(server);
        Ok(())
    }

    fn saved(&mut self, server: &ServerState, done: SaveCompletion) -> Result<(), WorldError> {
        done.result?;
        server
            .world()
            .complete_dirty_save(&self.owner, &done.job.batch)?;
        for (player, sequence) in done.job.acks {
            server.send_to(player, &packets::encode_ack(sequence));
        }
        Ok(())
    }

    fn flush_acks(&mut self, server: &ServerState) {
        for (player, sequence) in std::mem::take(&mut self.acks) {
            server.send_to(player, &packets::encode_ack(sequence));
        }
    }

    fn apply(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        context: &PlayerContext,
        packet: packets::BlockPacket,
    ) {
        match packet {
            packets::BlockPacket::Carried { slot } => {
                if context.ready {
                    if self
                        .inventories
                        .get(&player.id)
                        .map_or(0, |inv| inv.selected)
                        != slot
                    {
                        self.cancel_mining(server, player.id);
                    }
                    self.inventories.entry(player.id).or_default().selected = slot;
                }
            }
            packets::BlockPacket::Creative { slot, stack } => {
                let inventory = self.inventories.entry(player.id).or_default();
                if context.ready
                    && context.game_mode == GameMode::Creative
                    && stack
                        .is_none_or(|stack| bindings::block_item(stack.item, stack.count).is_some())
                {
                    inventory.set(slot, stack);
                }
                server.send_to(
                    player.id,
                    &packets::encode_inventory(slot, inventory.get(slot)),
                );
            }
            packets::BlockPacket::Click(click) => {
                let inventory = self.inventories.entry(player.id).or_default();
                if context.ready {
                    if let Some(stack) = inventory.click(
                        click,
                        context.game_mode,
                        self.drops.can_throw(context, &server.world().blocks()),
                    ) {
                        self.drops.throw(context, stack);
                    }
                }
                server.send_to(player.id, &inventory.content());
            }
            packets::BlockPacket::Close { window } => {
                if window == 0 && context.ready {
                    let inventory = self.inventories.entry(player.id).or_default();
                    inventory.close();
                    server.send_to(player.id, &inventory.content());
                }
            }
            packets::BlockPacket::Action { action, .. } => {
                if matches!(action, 3 | 4) && context.ready {
                    let inventory = self.inventories.entry(player.id).or_default();
                    if self.drops.can_throw(context, &server.world().blocks()) {
                        if let Some(stack) =
                            inventory.take(inventory.selected, if action == 3 { 64 } else { 1 })
                        {
                            self.drops.throw(context, stack);
                        }
                    }
                    server.send_to(
                        player.id,
                        &packets::encode_inventory(
                            inventory.selected,
                            inventory.get(inventory.selected),
                        ),
                    );
                } else if action == 6 && context.ready && context.game_mode != GameMode::Spectator {
                    let inventory = self.inventories.entry(player.id).or_default();
                    inventory.swap_hands();
                    server.send_to(player.id, &inventory.content());
                }
            }
            packets::BlockPacket::Place { .. } => unreachable!("routed to edit"),
        }
    }

    fn edit(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        context: &PlayerContext,
        packet: packets::BlockPacket,
    ) -> Result<(), WorldError> {
        match packet {
            packets::BlockPacket::Action {
                action,
                pos,
                sequence,
                ..
            } => {
                self.ack(player.id, sequence);
                if context.game_mode == GameMode::Survival {
                    self.mine(server, updates, player, context, action, pos)?;
                } else {
                    self.cancel_mining(server, player.id);
                    self.break_block(server, updates, player, context, action, pos)?;
                }
                self.correct(server, updates, player, context, pos);
            }
            packets::BlockPacket::Place {
                hand,
                hit,
                sequence,
            } => {
                self.ack(player.id, sequence);
                self.place_block(server, updates, player, context, hand, hit)?;
                if context.game_mode == GameMode::Survival {
                    let inventory = self.inventories.entry(player.id).or_default();
                    let index = inventory.hand(hand);
                    server.send_to(
                        player.id,
                        &packets::encode_inventory(index, inventory.get(index)),
                    );
                }
                self.correct(server, updates, player, context, hit.pos);
                self.correct(
                    server,
                    updates,
                    player,
                    context,
                    packets::adjacent(hit.pos, hit.face),
                );
            }
            _ => unreachable!("only block edits require Level access"),
        }
        Ok(())
    }

    fn ack(&mut self, player: PlayerId, sequence: i32) {
        self.acks
            .entry(player)
            .and_modify(|old| *old = (*old).max(sequence))
            .or_insert(sequence);
    }

    pub(super) fn correct(
        &self,
        server: &ServerState,
        updates: &WorldUpdates<'_>,
        player: &PlayerHandle,
        context: &PlayerContext,
        pos: BlockPos,
    ) {
        if super::in_world(pos) && context.has_chunk(pos) {
            if let Some(state) = updates.loaded_block(pos) {
                server.send_to(player.id, &packets::encode_block_update(pos, state));
            }
        }
    }

    pub(super) fn publish(
        &mut self,
        server: &ServerState,
        player: PlayerId,
        edit: &LevelBlockEdit,
    ) -> Result<(), WorldError> {
        // A replacement with the same state in this tick is still a new block.
        self.mining.retain(|&id, work| {
            if work.position == edit.pos {
                work.overlay(server, id, 255);
                return false;
            }
            true
        });
        server.send_to_chunk(
            edit.pos.chunk(),
            Some(player),
            &packets::encode_block_update(edit.pos, edit.after),
        );
        self.light_updates.extend(&edit.light_changed_chunks);
        Ok(())
    }

    fn flush_light(&mut self, server: &ServerState, updates: &WorldUpdates<'_>) {
        for pos in std::mem::take(&mut self.light_updates) {
            if let Some(data) = updates.light_payload(pos) {
                server.send_to_chunk(pos, None, &packets::encode_light(pos, &data));
            }
        }
    }
}
