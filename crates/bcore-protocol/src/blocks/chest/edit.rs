use bcore_core::BlockPos;
use bcore_worldgen::generation::{ChestEdit, ChestPlacement, LevelBlockChange, LevelBlockEdit};

use super::{
    supported, wire, BlockOwner, GameMode, PlayerContext, PlayerHandle, ServerState, WorldError,
    WorldUpdates,
};
use crate::blocks::collision;

fn delivered(ctx: &PlayerContext, changes: &[LevelBlockChange]) -> bool {
    changes
        .iter()
        .all(|change| ctx.has_chunk(change.pos) && crate::blocks::in_world(change.pos))
}

impl BlockOwner {
    pub(in crate::blocks) fn place_chest(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        ctx: &PlayerContext,
        pos: BlockPos,
        before: u32,
        request: ChestPlacement,
    ) -> Result<Option<LevelBlockEdit>, WorldError> {
        let now = server.clock_snapshot().game_time;
        let version = server.world().version();
        let players = server.players();
        let bodies: Vec<_> = players
            .iter()
            .filter(|p| p.id != player.id && !p.is_kicked())
            .filter_map(|p| {
                let other = p.context();
                (other.ready() && other.game_mode != GameMode::Spectator).then(|| other.body())
            })
            .collect();
        let result =
            updates.edit_chest(pos, before, ChestEdit::Place(request), now, |changes, _| {
                if !delivered(ctx, changes) {
                    return None;
                }
                for change in changes {
                    let cell = collision::cell(version, change.after)?;
                    if cell.intersects(change.pos, ctx.body())
                        || bodies.iter().any(|&body| cell.intersects(change.pos, body))
                    {
                        return None;
                    }
                }
                Some(())
            });
        let Some((edit, ())) = supported(pos, result)? else {
            return Ok(None);
        };
        let sound = wire::place_sound(pos, self.sound_seeds.next_long());
        let center = [pos.x, pos.y, pos.z].map(|v| f64::from(v) + 0.5);
        for viewer in players.into_iter().filter(|v| v.id != player.id) {
            super::send_sound(&viewer, center, std::iter::once(pos), &sound);
        }
        Ok(Some(edit))
    }

    pub(in crate::blocks) fn break_chest(
        &mut self,
        server: &ServerState,
        updates: &mut WorldUpdates<'_>,
        player: &PlayerHandle,
        ctx: &PlayerContext,
        pos: BlockPos,
        before: u32,
    ) -> Result<bool, WorldError> {
        let now = server.clock_snapshot().game_time;
        let reward = (ctx.game_mode == GameMode::Survival).then(|| {
            let kind = super::ChestKind::from_state(before).expect("chest removal");
            bcore_registry::registry_id("ITEM", kind.id()).expect("chest reward")
        });
        let result = updates.edit_chest(pos, before, ChestEdit::Break, now, |changes, slots| {
            if !delivered(ctx, changes) {
                return None;
            }
            self.drops.prepare_chest(
                pos,
                slots?,
                reward,
                server.rule(crate::game_rules::Rule::BlockDrops),
            )
        });
        let Some((edit, drops)) = supported(pos, result)? else {
            return Ok(false);
        };
        self.drops.commit_chest(drops);
        self.publish(server, player.id, &edit)?;
        Ok(true)
    }

    pub(in crate::blocks) fn close_changed_chests(
        &mut self,
        server: &ServerState,
        affected: impl Fn(BlockPos) -> bool,
    ) {
        let viewers: Vec<_> = self
            .inventories
            .iter()
            .filter_map(|(&id, inv)| {
                let view = inv.chest()?;
                view.layout.positions().any(&affected).then_some(id)
            })
            .collect();
        for id in viewers {
            self.close_chest(server, id, None);
        }
    }
}
