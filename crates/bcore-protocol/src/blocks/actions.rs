//! Supported instant creative destroy and full-cube placement validation.
use bcore_core::BlockPos;

use super::{bindings, packets, runtime::BlockOwner, PlayerContext};
use crate::gameplay::GameMode;
use crate::shared::{PlayerHandle, ServerState};
use crate::world_state::{WorldError, WorldUpdates};

impl BlockOwner {
    pub(super) fn break_block(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        context: &PlayerContext,
        action: u8,
        pos: BlockPos,
    ) -> Result<(), WorldError> {
        if context.game_mode != GameMode::Creative || action != 0 || !context.can_edit(pos) {
            return Ok(());
        }
        let Some(before) = updates.loaded_block(pos) else {
            return Ok(());
        };
        if !bindings::basic_state(before) {
            return Ok(());
        }
        if let Some(edit) = updates.edit_block(pos, before, bcore_registry::block_state::AIR)? {
            self.publish(server, player.id, &edit)?;
        }
        Ok(())
    }

    pub(super) fn place_block(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        context: &PlayerContext,
        hand: u8,
        hit: packets::BlockHit,
    ) -> Result<(), WorldError> {
        if !packets::hit_is_valid(hit) || !context.can_edit(hit.pos) {
            return Ok(());
        }
        let Some(clicked) = updates.loaded_block(hit.pos) else {
            return Ok(());
        };
        if !bindings::basic_state(clicked) {
            return Ok(());
        }
        let pos = packets::adjacent(hit.pos, hit.face);
        if !context.has_chunk(pos)
            || !super::in_world(pos)
            || context.overlaps(pos)
            || server
                .players()
                .iter()
                .any(|other| other.id != player.id && other.context().overlaps(pos))
        {
            return Ok(());
        }
        let Some(inventory) = self.inventories.get_mut(&player.id) else {
            return Ok(());
        };
        let slot = inventory.hand(hand);
        let Some(stack) = inventory.get(slot) else {
            return Ok(());
        };
        let Some(after) =
            bindings::placement_state(stack.numeric_id(), stack.count() as u8, hit.face)
        else {
            return Ok(());
        };
        let Some(before) = updates.loaded_block(pos) else {
            return Ok(());
        };
        if !bcore_worldgen::is_air(before) {
            return Ok(());
        }
        if let Some(edit) = updates.edit_block(pos, before, after)? {
            if context.game_mode == GameMode::Survival {
                inventory.take(slot, 1);
            }
            self.publish(server, player.id, &edit)?;
        }
        Ok(())
    }
}
