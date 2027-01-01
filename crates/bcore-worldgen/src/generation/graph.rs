//! Fresh-generation and loading dependencies for the two supported releases.
use std::sync::OnceLock;

use bcore_core::ChunkPos;

use crate::WorldgenVersion;

/// The order is shared within each release. Only `index_in` gives a native slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum ChunkStatus {
    Empty,
    StructureStarts,
    StructureReferences,
    Biomes,
    Noise,
    Surface,
    Carvers,
    Terrain,
    Features,
    InitializeLight,
    Light,
    Spawn,
    Full,
}

impl ChunkStatus {
    /// Legacy order for 26.2 and historical replays.
    pub const ALL: [Self; 12] = [
        Self::Empty,
        Self::StructureStarts,
        Self::StructureReferences,
        Self::Biomes,
        Self::Noise,
        Self::Surface,
        Self::Carvers,
        Self::Features,
        Self::InitializeLight,
        Self::Light,
        Self::Spawn,
        Self::Full,
    ];

    pub const ALL_26_3: [Self; 10] = [
        Self::Empty,
        Self::StructureStarts,
        Self::StructureReferences,
        Self::Biomes,
        Self::Terrain,
        Self::Features,
        Self::InitializeLight,
        Self::Light,
        Self::Spawn,
        Self::Full,
    ];

    const fn indices(statuses: &[Self]) -> [Option<usize>; Self::Full as usize + 1] {
        let mut slots = [None; Self::Full as usize + 1];
        let mut i = 0;
        while i < statuses.len() {
            slots[statuses[i] as usize] = Some(i);
            i += 1;
        }
        slots
    }

    pub const fn index_in(self, version: WorldgenVersion) -> Option<usize> {
        const LEGACY: [Option<usize>; ChunkStatus::Full as usize + 1] =
            ChunkStatus::indices(&ChunkStatus::ALL);
        const CURRENT: [Option<usize>; ChunkStatus::Full as usize + 1] =
            ChunkStatus::indices(&ChunkStatus::ALL_26_3);
        match version {
            WorldgenVersion::V26_2 => LEGACY[self as usize],
            WorldgenVersion::V26_3 => CURRENT[self as usize],
        }
    }

    pub fn parent_in(self, version: WorldgenVersion) -> Option<Self> {
        Some(version.statuses()[self.index_in(version)?.saturating_sub(1)])
    }

    // Unversioned accessors retain the 26.2 contract for shared status names.
    pub(super) const fn default_version(self) -> WorldgenVersion {
        match self {
            Self::Terrain => WorldgenVersion::V26_3,
            _ => WorldgenVersion::V26_2,
        }
    }

    /// For shared statuses this is the 26.2 index. Use `index_in` for live worlds.
    pub const fn index(self) -> usize {
        self.index_in(self.default_version()).unwrap()
    }

    pub fn parent(self) -> Self {
        self.parent_in(self.default_version()).unwrap()
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Empty => "minecraft:empty",
            Self::StructureStarts => "minecraft:structure_starts",
            Self::StructureReferences => "minecraft:structure_references",
            Self::Biomes => "minecraft:biomes",
            Self::Noise => "minecraft:noise",
            Self::Surface => "minecraft:surface",
            Self::Carvers => "minecraft:carvers",
            Self::Terrain => "minecraft:terrain",
            Self::Features => "minecraft:features",
            Self::InitializeLight => "minecraft:initialize_light",
            Self::Light => "minecraft:light",
            Self::Spawn => "minecraft:spawn",
            Self::Full => "minecraft:full",
        }
    }

    pub const fn chunk_type(self) -> &'static str {
        if matches!(self, Self::Full) {
            "LEVELCHUNK"
        } else {
            "PROTOCHUNK"
        }
    }

    pub const fn heightmaps_after(self) -> &'static [&'static str] {
        if matches!(
            self,
            Self::Empty
                | Self::StructureStarts
                | Self::StructureReferences
                | Self::Biomes
                | Self::Noise
                | Self::Surface
        ) {
            &["WORLD_SURFACE_WG", "OCEAN_FLOOR_WG"]
        } else {
            &[
                "WORLD_SURFACE",
                "OCEAN_FLOOR",
                "MOTION_BLOCKING",
                "MOTION_BLOCKING_NO_LEAVES",
            ]
        }
    }
}

impl WorldgenVersion {
    pub const fn statuses(self) -> &'static [ChunkStatus] {
        match self {
            Self::V26_2 => &ChunkStatus::ALL,
            Self::V26_3 => &ChunkStatus::ALL_26_3,
        }
    }

    pub const fn terrain_status(self) -> ChunkStatus {
        match self {
            Self::V26_2 => ChunkStatus::Carvers,
            Self::V26_3 => ChunkStatus::Terrain,
        }
    }
}

impl std::fmt::Display for ChunkStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Each entry applies at the exact chessboard distance, including ring zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkDependencies {
    version: WorldgenVersion,
    pub by_radius: Vec<ChunkStatus>,
}

impl ChunkDependencies {
    pub fn radius(&self) -> usize {
        self.by_radius.len().saturating_sub(1)
    }

    pub fn at_radius(&self, radius: usize) -> Option<ChunkStatus> {
        self.by_radius.get(radius).copied()
    }

    /// `None` corresponds to native getRadiusOf's absent-dependency exception.
    pub fn radius_of(&self, status: ChunkStatus) -> Option<usize> {
        status.index_in(self.version)?;
        self.by_radius
            .iter()
            .rposition(|&required| required >= status)
    }

    pub fn at(&self, source: ChunkPos, destination: ChunkPos) -> Option<ChunkStatus> {
        self.at_radius(chessboard_distance(source, destination) as usize)
    }
}

pub fn chessboard_distance(a: ChunkPos, b: ChunkPos) -> u32 {
    a.x.abs_diff(b.x).max(a.z.abs_diff(b.z))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkStep {
    pub index: usize,
    pub target: ChunkStatus,
    pub direct: ChunkDependencies,
    pub accumulated: ChunkDependencies,
    pub block_state_write_radius: i32,
}

impl ChunkStep {
    pub fn version(&self) -> WorldgenVersion {
        self.direct.version
    }

    /// Shared layer order for synchronous claims, worker dispatch and coverage.
    pub fn layers(&self) -> impl Iterator<Item = (ChunkStatus, usize)> + '_ {
        self.version()
            .statuses()
            .iter()
            .filter_map(|&status| self.layer_radius(status).map(|radius| (status, radius)))
    }

    pub fn layer_radius(&self, layer: ChunkStatus) -> Option<usize> {
        if layer == self.target {
            Some(0)
        } else {
            self.accumulated.radius_of(layer)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkPyramid {
    Generation,
    Loading,
}

impl ChunkPyramid {
    /// Unversioned callers use 26.2 for shared targets.
    pub fn step(self, target: ChunkStatus) -> &'static ChunkStep {
        self.step_for(target.default_version(), target).unwrap()
    }

    pub fn step_for(
        self,
        version: WorldgenVersion,
        target: ChunkStatus,
    ) -> Option<&'static ChunkStep> {
        let index = target.index_in(version)?;
        static GENERATION: OnceLock<Vec<ChunkStep>> = OnceLock::new();
        static LOADING: OnceLock<Vec<ChunkStep>> = OnceLock::new();
        static GENERATION_26_3: OnceLock<Vec<ChunkStep>> = OnceLock::new();
        static LOADING_26_3: OnceLock<Vec<ChunkStep>> = OnceLock::new();
        let cache = match (version, self) {
            (WorldgenVersion::V26_2, Self::Generation) => &GENERATION,
            (WorldgenVersion::V26_2, Self::Loading) => &LOADING,
            (WorldgenVersion::V26_3, Self::Generation) => &GENERATION_26_3,
            (WorldgenVersion::V26_3, Self::Loading) => &LOADING_26_3,
        };
        Some(&cache.get_or_init(|| self.build(version))[index])
    }

    fn build(self, version: WorldgenVersion) -> Vec<ChunkStep> {
        use ChunkStatus::*;
        let mut steps: Vec<ChunkStep> = Vec::with_capacity(version.statuses().len());
        for &target in version.statuses() {
            let direct = match (self, target) {
                (_, Empty) => vec![],
                (_, StructureStarts) => vec![Empty],
                (_, Light) => vec![InitializeLight; 2],
                (Self::Loading, _) => vec![target.parent_in(version).unwrap()],
                (_, StructureReferences) => vec![StructureStarts; 9],
                (_, Biomes) => rings(&[StructureReferences], StructureStarts, 8),
                (_, Noise | Terrain) => rings(&[Biomes, Biomes], StructureStarts, 8),
                (_, Surface) => rings(&[Noise, Biomes], StructureStarts, 8),
                (_, Carvers) => rings(&[Surface], StructureStarts, 8),
                (_, Features) => rings(&[version.terrain_status(); 2], StructureStarts, 8),
                (_, InitializeLight) => vec![Features],
                (_, Spawn) => vec![Light, Biomes],
                (_, Full) => vec![Spawn],
            };
            // A requirement S at distance r brings S's own accumulated footprint.
            // Taking the maximum status in every covered ring composes the pyramids.
            let mut accumulated = direct.clone();
            for (r, &required) in direct.iter().enumerate() {
                for (dr, &inherited) in steps[required.index_in(version).unwrap()]
                    .accumulated
                    .by_radius
                    .iter()
                    .enumerate()
                {
                    accumulated.resize(accumulated.len().max(r + dr + 1), Empty);
                    for status in &mut accumulated[..=r + dr] {
                        *status = (*status).max(inherited);
                    }
                }
            }
            let block_state_write_radius = match (self, target) {
                (Self::Generation, Noise | Surface | Carvers | Terrain) => 0,
                (Self::Generation, Features) => 1,
                _ => -1,
            };
            steps.push(ChunkStep {
                index: steps.len(),
                target,
                direct: ChunkDependencies {
                    version,
                    by_radius: direct,
                },
                accumulated: ChunkDependencies {
                    version,
                    by_radius: accumulated,
                },
                block_state_write_radius,
            });
        }
        steps
    }
}

fn rings(prefix: &[ChunkStatus], outer: ChunkStatus, radius: usize) -> Vec<ChunkStatus> {
    let mut result = prefix.to_vec();
    result.resize(radius + 1, outer);
    result
}

/// Order is X then Z within this task layer only. Separate requests keep their
/// actual execution history; this iterator does not impose a global source order.
pub fn layer_positions(center: ChunkPos, radius: usize) -> impl Iterator<Item = ChunkPos> {
    let r = radius as i32;
    (-r..=r).flat_map(move |dx| (-r..=r).map(move |dz| ChunkPos::new(center.x + dx, center.z + dz)))
}

pub const DECORATION_STEPS: [&str; 11] = [
    "RAW_GENERATION",
    "LAKES",
    "LOCAL_MODIFICATIONS",
    "UNDERGROUND_STRUCTURES",
    "SURFACE_STRUCTURES",
    "STRONGHOLDS",
    "UNDERGROUND_ORES",
    "UNDERGROUND_DECORATION",
    "FLUID_SPRINGS",
    "VEGETAL_DECORATION",
    "TOP_LAYER_MODIFICATION",
];

#[cfg(test)]
#[path = "graph_tests.rs"]
mod tests;
