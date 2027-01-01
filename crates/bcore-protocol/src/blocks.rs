//! Tick-owned inventory and block actions on already loaded Level data.
mod actions;
mod bindings;
mod chest;
mod collision;
mod contact;
mod drops;
mod inventory;
mod life;
mod mining;
mod movement;
pub mod packets;
mod profile;
mod queue;
mod runtime;
mod saving;
mod stack;

use std::collections::BTreeSet;
use std::sync::Arc;

use bcore_core::BlockPos;

use crate::gameplay::GameMode;

pub(crate) use drops::DropSnapshot;
pub use life::Status;
pub(crate) use profile::{FirstInventory, Key as ProfileKey, Login, Reservations};
pub(crate) use queue::{BlockQueue, GameAction, PendingActions, WorldCommand};
pub(crate) use runtime::BlockOwner;

#[derive(Debug, Clone)]
pub(crate) struct PlayerContext {
    pub position: [f64; 3],
    pub rotation: [f32; 2],
    pub spawn: [f64; 3],
    pub grounded: bool,
    pub game_mode: GameMode,
    /// Invalidates continuous actions even if a transition is reversed between ticks.
    pub interaction_epoch: u64,
    /// An old stream callback cannot restore a retired subscription after /tp.
    pub terrain_epoch: u64,
    pub loaded: Arc<BTreeSet<(i32, i32)>>,
    pub pending_teleport: Option<i32>,
    pub next_teleport: i32,
    pub player_loaded: bool,
    pub life: life::Life,
    /// Advances only on committed player drops. Old profiles have no checkpoint.
    drop_random: Option<bcore_worldgen::loot::LegacyRandom>,
    /// Connection-local creative drop budget. Respawning keeps the connection.
    creative_drops: drops::CreativeDrops,
    motion: movement::PlayerMotion,
}

impl Default for PlayerContext {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [0.0; 2],
            spawn: [0.0; 3],
            grounded: false,
            game_mode: GameMode::Survival,
            interaction_epoch: 0,
            terrain_epoch: 0,
            loaded: Arc::new(BTreeSet::new()),
            pending_teleport: None,
            next_teleport: 2,
            player_loaded: false,
            life: life::Life::default(),
            drop_random: None,
            creative_drops: Default::default(),
            motion: movement::PlayerMotion::default(),
        }
    }
}

impl PlayerContext {
    pub fn ready(&self) -> bool {
        self.player_loaded && self.pending_teleport.is_none() && self.life.alive()
    }

    fn body(&self) -> collision::Aabb {
        let bounds = bindings::player_bounds();
        let height = if self.motion.sneaking() {
            1.5
        } else {
            bounds.height
        };
        collision::Aabb::at(self.position, bounds.width, height)
    }

    fn has_chunk(&self, pos: BlockPos) -> bool {
        self.loaded.contains(&(pos.chunk().x, pos.chunk().z))
    }

    fn hears(&self, center: [f64; 3], mut positions: impl Iterator<Item = BlockPos>) -> bool {
        positions.any(|p| self.has_chunk(p))
            && self
                .position
                .into_iter()
                .zip(center)
                .map(|(a, b)| (a - b) * (a - b))
                .sum::<f64>()
                < 16. * 16.
    }

    fn can_edit(&self, pos: BlockPos) -> bool {
        matches!(self.game_mode, GameMode::Survival | GameMode::Creative) && self.can_reach(pos, 1.)
    }

    fn can_reach(&self, pos: BlockPos, margin: f64) -> bool {
        let bounds = bindings::player_bounds();
        let eyes = [
            self.position[0],
            self.position[1] + self.eye_height(),
            self.position[2],
        ];
        let addition = if self.game_mode == GameMode::Creative {
            bounds.creative_block_range_addition
        } else {
            0.0
        };
        self.ready()
            && self.has_chunk(pos)
            && in_world(pos)
            && packets::within_reach(eyes, pos, bounds.block_range_default + addition + margin)
    }

    fn overlaps(&self, pos: BlockPos) -> bool {
        if !self.ready() || self.game_mode == GameMode::Spectator {
            return false;
        }
        self.body().intersects(collision::Aabb::at(
            [pos.x as f64 + 0.5, pos.y as f64, pos.z as f64 + 0.5],
            1.0,
            1.0,
        ))
    }

    fn eye_height(&self) -> f64 {
        if self.motion.sneaking() {
            f64::from(1.27f32)
        } else {
            bindings::player_bounds().eye_height
        }
    }
}

fn in_world(pos: BlockPos) -> bool {
    (crate::chunk::MIN_Y..=crate::chunk::MAX_Y).contains(&pos.y)
        && (-30_000_000..30_000_000).contains(&pos.x)
        && (-30_000_000..30_000_000).contains(&pos.z)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pillar_tests;
