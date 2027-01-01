//! Creative destruction and placement in either hand on delivered terrain.
use bcore_core::BlockPos;
use bcore_worldgen::block_entity::ChestKind;
use bcore_worldgen::block_predicate::Direction;
use bcore_worldgen::generation::ChestPlacement;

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
        if ChestKind::from_state(before).is_some() {
            self.break_chest(server, updates, player, context, pos, before)?;
            return Ok(());
        }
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
        if !(bindings::basic_state(clicked)
            || context.motion.shift && ChestKind::from_state(clicked).is_some())
        {
            return Ok(());
        }
        let pos = packets::adjacent(hit.pos, hit.face);
        if !context.has_chunk(pos) || !super::in_world(pos) {
            return Ok(());
        }
        let Some(inventory) = self.inventories.get(&player.id) else {
            return Ok(());
        };
        let slot = inventory.hand(hand);
        let Some(stack) = inventory.get(slot) else {
            return Ok(());
        };
        if !stack.persistent_patch().is_empty() {
            return Ok(());
        }
        let Some(before) = updates.loaded_block(pos) else {
            return Ok(());
        };
        let edit = if let Some(kind) = bindings::chest_item(stack.gameplay_id()) {
            let request = ChestPlacement {
                kind,
                yaw: context.rotation[0],
                face: Direction::ALL[hit.face as usize],
                secondary: context.motion.shift,
            };
            self.place_chest(server, updates, player, context, pos, before, request)?
        } else {
            let Some(after) =
                bindings::placement_state(stack.gameplay_id(), stack.count() as u8, hit.face)
            else {
                return Ok(());
            };
            if !bcore_worldgen::is_air(before)
                || context.overlaps(pos)
                || server
                    .players()
                    .iter()
                    .any(|other| other.id != player.id && other.context().overlaps(pos))
            {
                return Ok(());
            }
            updates.edit_block(pos, before, after)?
        };
        if let Some(edit) = edit {
            if context.game_mode == GameMode::Survival {
                self.inventories
                    .get_mut(&player.id)
                    .expect("placing inventory")
                    .take(slot, 1);
            }
            self.publish(server, player.id, &edit)?;
        }
        Ok(())
    }
}
