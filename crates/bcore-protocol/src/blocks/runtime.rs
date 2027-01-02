//! Tick-owned inventories, ordered edits, viewer publication and coalesced acknowledgements.
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use bcore_core::BlockPos;
use bcore_worldgen::generation::LevelBlockEdit;

use super::inventory::Inventory;
use super::queue::{Work, WorldCommand};
use super::saving::{SaveCompletion, SaveJob, SaveWorker};
use super::{bindings, packets, GameAction, PlayerContext};
use super::{drops::Drops, mining::Mining};
use crate::gameplay::GameMode;
use crate::shared::{PlayerHandle, PlayerId, ServerState};
use crate::world_state::{WorldError, WorldMutationOwner, WorldUpdates};

const PLAYER_SAVE_INTERVAL: u32 = 6000;

pub(crate) struct BlockOwner {
    pub(super) owner: WorldMutationOwner,
    pub(super) inventories: BTreeMap<PlayerId, Inventory>,
    pub(super) mining: BTreeMap<PlayerId, Mining>,
    pub(super) drops: Drops,
    /// Runtime ignition draws are independent of terrain, features and loot.
    pub(super) fire_random: bcore_worldgen::loot::LegacyRandom,
    pub(super) sound_random: bcore_worldgen::loot::LegacyRandom,
    pub(super) sound_seeds: bcore_worldgen::loot::LegacyRandom,
    acks: BTreeMap<PlayerId, i32>,
    light_updates: BTreeSet<bcore_core::ChunkPos>,
    deferred: Option<super::queue::QueuedAction>,
    since_save: u32,
    saver: SaveWorker,
}

impl BlockOwner {
    pub(crate) fn new(server: &ServerState) -> Result<Self, WorldError> {
        bcore_worldgen::loot::LootEngine::vanilla()
            .and_then(|_| {
                bcore_worldgen::loot::LootEngine::vanilla_for(server.world().version().worldgen())
            })
            .map_err(|_| WorldError::Mutation("invalid gameplay item and loot catalog"))?;
        Ok(Self {
            owner: server.world().bind_mutations()?,
            inventories: BTreeMap::new(),
            mining: BTreeMap::new(),
            drops: Drops::load(server.world())?,
            fire_random: bcore_worldgen::loot::LegacyRandom::new(server.world().seed()),
            sound_random: bcore_worldgen::loot::LegacyRandom::new(
                server.world().seed() ^ 0x534f554e44,
            ),
            sound_seeds: bcore_worldgen::loot::LegacyRandom::new(
                server.world().seed() ^ 0x5345454453,
            ),
            acks: BTreeMap::new(),
            light_updates: BTreeSet::new(),
            deferred: None,
            since_save: 0,
            saver: SaveWorker::new(server.world().store().cloned(), server.world().seed())?,
        })
    }

    pub(crate) fn tick(&mut self, server: &ServerState) -> Result<(), WorldError> {
        if let Some(done) = self.saver.poll()? {
            self.saved(server, done)?;
        }
        // Identify transient departures first. leave() transfers a persistent
        // handle before releasing the registry lock, so retire() can always
        // snapshot its last tick before we remove any private slots.
        let mut departed: BTreeSet<_> = self
            .inventories
            .keys()
            .copied()
            .filter(|&id| {
                server
                    .player(id)
                    .is_none_or(|p| p.is_kicked() && p.first_inventory.is_none())
            })
            .collect();
        departed.extend(server.profiles.retire(&self.inventories));
        for id in departed {
            self.close_chest(server, id, None);
            self.inventories.remove(&id);
        }
        self.since_save = self.since_save.saturating_add(1);
        self.drain_actions(server)?;
        self.tick_players(server);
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
            let work = match self
                .deferred
                .take()
                .map(Work::Player)
                .or_else(|| server.blocks.pop())
            {
                Some(Work::Player(work)) => work,
                Some(Work::Console(command)) => {
                    if !server.is_shutting_down() {
                        Self::world_command(server, None, command);
                    }
                    continue;
                }
                None => break,
            };
            let player = &work.player;
            let outcome = if server.is_shutting_down()
                || work.player.is_kicked()
                || !server.has_player(&work.player)
            {
                if let GameAction::Command { source, .. } = work.action {
                    Self::command_reply(server, source, Err("Игрок вышел с сервера"));
                    Ok(())
                } else {
                    Err(WorldError::Mutation("inactive gameplay connection"))
                }
            } else if let GameAction::World(command) = work.action {
                Self::world_command(server, Some(player), command);
                Ok(())
            } else if let GameAction::Feedback(bytes) = work.action {
                if server.rule(crate::game_rules::Rule::SendCommandFeedback) {
                    player.outbox.push(&bytes);
                }
                Ok(())
            } else {
                // Resolve state in FIFO order. A queued edit sees the preceding
                // accepted move and never a later mode change or client prediction.
                if let Some(first) = &player.first_inventory {
                    self.inventories
                        .entry(player.id)
                        .or_insert_with(|| first.adopt());
                }
                let mut context = player.context();
                let outcome = match work.action {
                    GameAction::Block(ref packet)
                        if matches!(
                            packet,
                            packets::BlockPacket::Place { .. }
                                | packets::BlockPacket::Action { action: 0..=2, .. }
                        ) || matches!(packet, packets::BlockPacket::Click(_))
                            && self.viewing(player.id).is_some() =>
                    {
                        if updates.is_none() {
                            updates = world.try_updates(&self.owner)?;
                        }
                        let Some(batch) = &mut updates else {
                            self.deferred = Some(work);
                            break;
                        };
                        self.edit(server, batch, player, &mut context, packet.clone())
                    }
                    action => {
                        self.apply(server, player, &mut context, action);
                        Ok(())
                    }
                };
                self.validate_eating(player, &mut context);
                self.publish_player(server, player, context);
                outcome
            };
            let _ = work.reply.send(outcome);
        }
        if let Some(batch) = &updates {
            self.flush_light(server, batch);
        }
        if !self.saver.active() {
            let batch = if world.has_dirty_chunks() {
                if updates.is_none() {
                    updates = world.try_updates(&self.owner)?;
                }
                let Some(batch) = updates else { return Ok(()) };
                Some(batch.dirty_snapshot()?)
            } else {
                None
            };
            let profiles = if world.store().is_some() {
                let all = self.since_save >= PLAYER_SAVE_INTERVAL;
                if all {
                    self.since_save = 0;
                }
                let changed = self
                    .inventories
                    .iter_mut()
                    .filter_map(|(&id, inv)| inv.take_dirty().then_some(id))
                    .collect();
                server.profiles.batch(&self.inventories, &changed, all)
            } else {
                Default::default()
            };
            let drops = world.store().and_then(|_| self.drops.snapshot(false));
            let settings = world.store().and_then(|_| world.settings().snapshot(false));
            if batch.is_none() && profiles.is_empty() && drops.is_none() && settings.is_none() {
                self.flush_acks(server);
            } else {
                let saving_drops = drops.is_some();
                self.saver.start(SaveJob {
                    batch: batch.unwrap_or_default(),
                    drops,
                    settings,
                    profiles,
                    acks: std::mem::take(&mut self.acks),
                })?;
                if saving_drops {
                    self.drops.submitted();
                }
            }
        }
        Ok(())
    }

    pub(crate) fn finish(&mut self, server: &ServerState) -> Result<(), WorldError> {
        server.clear_trapped_chests();
        if let Some(done) = self.saver.finish()? {
            self.saved(server, done)?;
        }
        let world = server.world();
        let job = SaveJob {
            batch: world.final_dirty_snapshot(&self.owner)?,
            drops: world.store().and_then(|_| self.drops.snapshot(true)),
            settings: world.store().and_then(|_| world.settings().snapshot(true)),
            profiles: server
                .profiles
                .batch(&self.inventories, &BTreeSet::new(), true),
            acks: std::mem::take(&mut self.acks),
        };
        let result = job.write(world.store(), world.seed());
        self.saved(server, SaveCompletion { job, result })
    }

    fn saved(&mut self, server: &ServerState, done: SaveCompletion) -> Result<(), WorldError> {
        if let Err(error) = done.result {
            if done.job.drops.is_some() {
                self.drops.save_failed();
            }
            return Err(error);
        }
        server
            .world()
            .complete_dirty_save(&self.owner, &done.job.batch)?;
        if server.world().store().is_some() {
            server.profiles.saved(&done.job.profiles);
            if let Some(settings) = &done.job.settings {
                server.world().settings().saved(settings);
            }
        }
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

    fn world_command(server: &ServerState, sender: Option<&PlayerHandle>, command: WorldCommand) {
        let source = sender.map(|p| p.id);
        if sender.is_some_and(|p| !server.is_op(&p.name)) {
            return Self::command_reply(server, source, Err("Требуются права оператора"));
        }
        let text = match command {
            WorldCommand::Rule(rule) => return server.apply_rule(source, rule),
            WorldCommand::Weather(weather) => return server.apply_weather(source, weather),
            WorldCommand::SetDayTime(ticks) => {
                server.set_day_time(ticks);
                format!("Set the time to {ticks}")
            }
            WorldCommand::Difficulty(setting) => {
                if let Some(mode) = setting {
                    server.set_difficulty(mode);
                }
                format!("Сложность: {:?}", server.difficulty())
            }
            WorldCommand::Stop => {
                if let Some(player) = sender {
                    server.broadcast(&crate::chat::encode_profileless_chat(
                        "Server shutting down",
                        crate::chat::CHAT_TYPE_SAY_COMMAND,
                        &player.name,
                    ));
                }
                return server.request_shutdown();
            }
        };
        Self::command_reply(server, source, Ok(text));
    }

    fn apply(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        context: &mut PlayerContext,
        action: GameAction,
    ) {
        match action {
            GameAction::World(_) | GameAction::Feedback(_) => {
                unreachable!("handled before player edits")
            }
            GameAction::Confirm(id, movement) => {
                if context.pending_teleport == Some(id) {
                    context.pending_teleport = None;
                    if let Some(mut movement) = movement {
                        // A stationary echo is valid before the new terrain has arrived.
                        if movement.position == Some(context.position) {
                            movement.position = None;
                        }
                        context.move_player(movement, &server.world().blocks(), player);
                    }
                }
            }
            GameAction::Loaded => context.player_loaded = true,
            GameAction::Move(movement) => {
                context.move_player(movement, &server.world().blocks(), player)
            }
            GameAction::Mode(mode) => {
                if context.life.alive() && server.is_op(&player.name) {
                    self.change_mode(server, player, context, mode);
                }
            }
            GameAction::Block(packet) => self.interact(server, player, context, packet),
            GameAction::Command { source, command } => {
                let result = self.player_command(server, player, context, source, command);
                Self::command_reply(server, source, result);
            }
        }
    }

    fn interact(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        context: &mut PlayerContext,
        packet: packets::BlockPacket,
    ) {
        if self.viewing(player.id).is_some() {
            match packet {
                packets::BlockPacket::Use { sequence, .. }
                | packets::BlockPacket::ChangeDestroyDirection { sequence, .. } => {
                    self.ack(player.id, sequence);
                    return;
                }
                packets::BlockPacket::Creative { .. }
                | packets::BlockPacket::CreativeDrop(_)
                | packets::BlockPacket::Action { .. } => {
                    self.inventories[&player.id].sync_player_slots(player);
                    return;
                }
                packets::BlockPacket::Close { window } => {
                    if self.inventories[&player.id].window() == window {
                        self.close_chest(server, player.id, Some(context));
                    } else {
                        player.outbox.push(&self.inventories[&player.id].content());
                    }
                    return;
                }
                _ => {}
            }
        }
        match packet {
            packets::BlockPacket::ChangeDestroyDirection {
                pos,
                face,
                sequence,
            } => {
                self.ack(player.id, sequence);
                if context.can_edit(pos) {
                    if let Some(work) = self.mining.get_mut(&player.id).filter(|work| {
                        work.position == pos && context.game_mode == GameMode::Survival
                    }) {
                        work.face = face;
                    }
                }
            }
            packets::BlockPacket::Respawn => self.respawn(server, player, context),
            packets::BlockPacket::Input { flags } => {
                if context.ready() {
                    context.set_shift(flags & 0x20 != 0, &server.world().blocks());
                }
            }
            packets::BlockPacket::Sprint { enabled } => {
                if context.ready() {
                    context.motion.sprinting = enabled;
                }
            }
            packets::BlockPacket::Use { hand, sequence } => {
                self.ack(player.id, sequence);
                self.start_eating(server, player, context, hand);
            }
            packets::BlockPacket::Carried { slot } => {
                if context.ready() {
                    if self
                        .inventories
                        .get(&player.id)
                        .map_or(0, |inv| inv.selected)
                        != slot
                    {
                        self.cancel_mining(server, player.id);
                    }
                    self.inventories.entry(player.id).or_default().select(slot);
                }
            }
            packets::BlockPacket::CreativeDrop(stack) => {
                if context.game_mode == GameMode::Creative
                    && self.drops.can_throw(context, &server.world().blocks())
                    && Self::creative_stack_allowed(server, stack.as_ref())
                    && context
                        .creative_drops
                        .admit(server.clock_snapshot().game_time)
                {
                    if let Some(stack) = stack {
                        self.drops.throw(player, context, stack);
                        self.inventories
                            .entry(player.id)
                            .or_default()
                            .mark_profile_dirty();
                    }
                }
            }
            packets::BlockPacket::Creative { slot, stack } => {
                let inventory = self.inventories.entry(player.id).or_default();
                if context.ready()
                    && context.game_mode == GameMode::Creative
                    && Self::creative_stack_allowed(server, stack.as_ref())
                {
                    inventory.set(slot, stack);
                }
                server.send_to(
                    player.id,
                    &packets::inventory_slot(slot, inventory.get(slot)),
                );
            }
            packets::BlockPacket::Click(click) => {
                let inventory = self.inventories.entry(player.id).or_default();
                if context.ready() {
                    if let Some(stack) = inventory.click(
                        click,
                        context.game_mode,
                        self.drops.can_throw(context, &server.world().blocks()),
                    ) {
                        self.drops.throw(player, context, stack);
                    }
                }
                server.send_to(player.id, &inventory.content());
            }
            packets::BlockPacket::Close { window } => {
                if window == 0 && context.ready() {
                    let inventory = self.inventories.entry(player.id).or_default();
                    inventory.close();
                    self.drops
                        .drop_remainder(inventory, player, context, server);
                    server.send_to(player.id, &inventory.content());
                }
            }
            packets::BlockPacket::Action { action, .. } => {
                if action == 5 {
                    context.life.stop_eating(player);
                } else if matches!(action, 3 | 4) && context.ready() {
                    let inventory = self.inventories.entry(player.id).or_default();
                    if self.drops.can_throw(context, &server.world().blocks()) {
                        if let Some(stack) =
                            inventory.take(inventory.selected, if action == 3 { 64 } else { 1 })
                        {
                            self.drops.throw(player, context, stack);
                        }
                    }
                    server.send_to(
                        player.id,
                        &packets::inventory_slot(
                            inventory.selected,
                            inventory.get(inventory.selected),
                        ),
                    );
                } else if action == 6 && context.ready() && context.game_mode != GameMode::Spectator
                {
                    context.life.stop_eating(player);
                    let inventory = self.inventories.entry(player.id).or_default();
                    inventory.swap_hands();
                    server.send_to(player.id, &inventory.content());
                }
            }
            packets::BlockPacket::Place { .. } => unreachable!("routed to edit"),
        }
    }

    fn creative_stack_allowed(
        server: &ServerState,
        stack: Option<&bcore_worldgen::loot::ItemStack>,
    ) -> bool {
        stack.is_none_or(|stack| {
            super::stack::admitted(stack)
                && bindings::creative_stack(stack)
                && bcore_worldgen::loot::LootEngine::vanilla_for(
                    server.world().version().worldgen(),
                )
                .is_ok_and(|engine| engine.owns(stack))
        })
    }

    fn edit(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        context: &mut PlayerContext,
        packet: packets::BlockPacket,
    ) -> Result<(), WorldError> {
        match packet {
            packets::BlockPacket::Action {
                action,
                pos,
                face,
                sequence,
            } => {
                self.ack(player.id, sequence);
                if self.viewing(player.id).is_some() {
                    self.correct(server, updates, player, context, pos);
                    return Ok(());
                }
                if action == 0 {
                    context.life.stop_eating(player);
                }
                if context.game_mode == GameMode::Survival {
                    self.mine(server, updates, player, context, action, pos, face)?;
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
                if self.viewing(player.id).is_none() {
                    if self.open_chest(server, updates, player, context, hit)? {
                        return Ok(());
                    }
                    self.place_block(server, updates, player, context, hand, hit)?;
                }
                if context.game_mode == GameMode::Survival {
                    let inventory = self.inventories.entry(player.id).or_default();
                    let index = inventory.hand(hand);
                    server.send_to(
                        player.id,
                        &packets::inventory_slot(index, inventory.get(index)),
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
            packets::BlockPacket::Click(click) => {
                self.click_chest(server, updates, player, context, click)?
            }
            _ => unreachable!("only block edits and chest transfers require Level access"),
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
        let affected = |p| edit.pos == p || edit.neighbors.iter().any(|n| n.pos == p);
        // A replacement with the same state in this tick is still a new block.
        self.mining.retain(|&id, work| {
            if affected(work.position) {
                work.overlay(server, id, 255);
                return false;
            }
            true
        });
        if bcore_worldgen::block_entity::ChestKind::from_state(edit.before).is_some()
            || bcore_worldgen::block_entity::ChestKind::from_state(edit.after).is_some()
        {
            self.close_changed_chests(server, affected);
        }
        if bcore_worldgen::is_air(edit.after) || edit.after == bcore_registry::block_state::WATER {
            server.send_to_chunk(
                edit.pos.chunk(),
                Some(player),
                &packets::break_event(edit.pos, edit.before),
            );
        }
        server.send_to_chunk(
            edit.pos.chunk(),
            Some(player),
            &packets::encode_block_update(edit.pos, edit.after),
        );
        for change in &edit.neighbors {
            server.send_to_chunk(
                change.pos.chunk(),
                None,
                &packets::encode_block_update(change.pos, change.after),
            );
        }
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
