//! Quiescent UNKNOWN loading tickets: retained minima, no clock or expiry.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bcore_core::ChunkPos;

use super::super::{ChunkPyramid, ChunkStatus, Key};
use crate::WorldgenVersion;

pub const FULL_CHUNK_LEVEL: u8 = 33;
const BLOCK_TICKING_LEVEL: u8 = 32;
const ENTITY_TICKING_LEVEL: u8 = 31;

/// Eligibility from a ticket. Live ticking also requires registration and ready neighbours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FullChunkStatus {
    Inaccessible,
    Full,
    BlockTicking,
    EntityTicking,
}

impl FullChunkStatus {
    pub const fn at_level(level: u8) -> Self {
        if level <= ENTITY_TICKING_LEVEL {
            Self::EntityTicking
        } else if level <= BLOCK_TICKING_LEVEL {
            Self::BlockTicking
        } else if level <= FULL_CHUNK_LEVEL {
            Self::Full
        } else {
            Self::Inaccessible
        }
    }

    pub fn ticket_level(self, version: WorldgenVersion) -> u8 {
        match self {
            Self::Inaccessible => version.maximum_loading_level(),
            Self::Full => FULL_CHUNK_LEVEL,
            Self::BlockTicking => BLOCK_TICKING_LEVEL,
            Self::EntityTicking => ENTITY_TICKING_LEVEL,
        }
    }
}

impl WorldgenVersion {
    fn full_step(self) -> &'static super::super::graph::ChunkStep {
        ChunkPyramid::Generation
            .step_for(self, ChunkStatus::Full)
            .expect("FULL step")
    }

    /// ChunkLevel.byStatus uses the FULL step's accumulated radius, not ordinals.
    pub fn ticket_level(self, status: ChunkStatus) -> Option<u8> {
        Some(FULL_CHUNK_LEVEL + self.full_step().layer_radius(status)? as u8)
    }

    pub fn maximum_loading_level(self) -> u8 {
        FULL_CHUNK_LEVEL + self.full_step().accumulated.radius() as u8
    }

    pub fn generation_status(self, level: u8) -> Option<ChunkStatus> {
        if level <= FULL_CHUNK_LEVEL {
            Some(ChunkStatus::Full)
        } else {
            self.full_step()
                .accumulated
                .at_radius(usize::from(level - FULL_CHUNK_LEVEL))
        }
    }
}

/// Compatibility helpers for unversioned 26.2 callers and historical replay.
pub fn ticket_level(status: ChunkStatus) -> u8 {
    status
        .default_version()
        .ticket_level(status)
        .expect("known chunk status")
}

pub fn maximum_loading_level() -> u8 {
    WorldgenVersion::V26_2.maximum_loading_level()
}

pub fn generation_status(level: u8) -> Option<ChunkStatus> {
    WorldgenVersion::V26_2.generation_status(level)
}

#[derive(Default)]
pub(super) struct LoadingTickets {
    sources: BTreeMap<Key, u8>,
    levels: BTreeMap<Key, u8>,
    pending: VecDeque<(Key, u8)>,
}

impl LoadingTickets {
    pub fn add(&mut self, pos: ChunkPos, level: u8) {
        let key = (pos.x, pos.z);
        if self.sources.get(&key).is_some_and(|&old| old <= level) {
            return;
        }
        self.sources.insert(key, level);
        self.pending.push_back((key, level));
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Relax all eight adjacent chunks at cost one, stopping at the unloaded
    /// boundary. Returns changed positions only, for the holder's two passes.
    pub fn settle(&mut self, version: WorldgenVersion) -> Vec<(ChunkPos, u8)> {
        let mut changed = BTreeSet::new();
        let maximum = version.maximum_loading_level();
        while let Some(((x, z), level)) = self.pending.pop_front() {
            if level > maximum || self.levels.get(&(x, z)).is_some_and(|&old| old <= level) {
                continue;
            }
            self.levels.insert((x, z), level);
            changed.insert((x, z));
            if level == maximum {
                continue;
            }
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if dx != 0 || dz != 0 {
                        self.pending.push_back(((x + dx, z + dz), level + 1));
                    }
                }
            }
        }
        changed
            .into_iter()
            .map(|key| (ChunkPos::new(key.0, key.1), self.levels[&key]))
            .collect()
    }
}
