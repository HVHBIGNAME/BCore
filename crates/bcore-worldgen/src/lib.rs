#![forbid(unsafe_code)]
//! Deterministic world generation for BCore, targeting Minecraft Java 26.2 and 26.3.
//!
//! [`GenerationWorld`] retains status claims, structure starts and mutable
//! feature neighbours across requests. Its results include explicit coverage
//! of the implemented generation stages and missing feature operations.
//!
//! [`WorldGenerator::generate_chunk`] is the older procedural prototype.
//! Native component fixtures and captured-region tests document the current
//! coverage; passing those samples does not imply complete vanilla parity.

use bcore_core::ChunkPos;
use std::sync::OnceLock;

#[cfg(test)]
extern crate self as bcore_worldgen;
#[cfg(test)]
mod reference_26_1;
#[cfg(test)]
#[path = "../tests/support/registry_26_1.rs"]
mod registry_26_1;
#[cfg(test)]
#[path = "../tests/support/spawn_26_1.rs"]
mod spawn_26_1;

pub mod aquifer;
mod assets;
pub mod base_features;
pub mod beardifier;
pub mod biome;
pub mod biome_zoom;
pub mod block_entity;
pub mod block_predicate;
pub mod carver;
pub mod decoration;
pub mod density;
#[cfg(test)]
mod density_materials_tests;
pub mod desert_well;
pub mod dripstone;
pub mod dungeon;
mod fast_hash;
pub mod feature_sorter;
pub mod feature_world;
pub mod features;
mod fossil;
pub mod generated_entity;
pub mod generation;
pub mod geode;
mod heightmap;
pub mod lighting;
pub mod loot;
pub mod lush_caves;
pub mod misc_features;
pub mod mth;
pub mod noise;
pub mod noise_perlin;
pub mod ore;
pub mod ore_vein;
pub mod placement;
pub mod random;
mod region;
pub mod sculk;
pub mod simplex;
pub mod spawn;
pub mod structure;
pub mod surface;
pub mod surface_builder;
#[cfg(test)]
mod surface_builder_pipeline_tests;
pub mod surface_rules;
#[cfg(test)]
mod terrain_cache;
pub mod tick_queue;
pub mod tick_request;
pub mod tree;

pub use generation::{GenerationCoverage, GenerationError, GenerationResult, GenerationWorld};
pub use heightmap::{is_air, RuntimeHeightmaps, WorldgenHeightmaps};
pub use noise::{fbm2, fbm3, hash_2d, splitmix64, value_noise_2d, value_noise_3d};

/// Width and depth of a chunk column in blocks.
pub const CHUNK_SIZE: usize = 16;
/// Lowest block Y coordinate of the overworld.
pub const MIN_Y: i32 = -64;
/// Total overworld height in blocks.
pub const WORLD_HEIGHT: i32 = 384;
/// Highest block Y coordinate of the overworld.
pub const MAX_Y: i32 = MIN_Y + WORLD_HEIGHT - 1;
/// Sea level: the water *surface* plane. Water occupies `y < SEA_LEVEL`.
pub const SEA_LEVEL: i32 = 63;
/// The highest Y a water block occupies.
///
/// Vanilla's sea level is 63 but its topmost water block is at y=62 — measured
/// over 49 real overworld chunks by `scripts/analyze_fluid_rules.py`. Filling up
/// to `SEA_LEVEL` inclusive would put water one block too high.
pub const WATER_SURFACE_Y: i32 = SEA_LEVEL - 1;
/// Terrain is clamped into this band so caves and bedrock always have room.
pub const MIN_SURFACE: i32 = 40;
/// Highest terrain the generator will produce.
pub const MAX_SURFACE: i32 = 140;
/// Deepslate replaces stone below this Y.
pub const DEEPSLATE_Y: i32 = 0;

/// Block-state IDs in the authenticated target registry.
pub use bcore_registry::block_state as block;

/// Network biome ids from the `minecraft:worldgen/biome` registry sync
/// (`scripts/extract_biomes.py`).
pub use bcore_registry::biome as biome_id;

/// The biomes BCore generates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Biome {
    Ocean,
    FrozenOcean,
    Beach,
    River,
    Plains,
    Forest,
    BirchForest,
    DarkForest,
    Taiga,
    SnowyPlains,
    Desert,
    Savanna,
    Jungle,
    Swamp,
    MushroomFields,
    Mountains,
    SnowyMountains,
}

impl Biome {
    /// Snow replaces the surface block above this Y in [`Biome::Mountains`].
    pub const SNOW_LINE: i32 = 105;

    /// The network biome id sent in the chunk's biome container.
    pub fn network_id(self) -> u32 {
        match self {
            Biome::Ocean => biome_id::OCEAN,
            Biome::FrozenOcean => biome_id::FROZEN_OCEAN,
            Biome::Beach => biome_id::BEACH,
            Biome::River => biome_id::RIVER,
            Biome::Plains => biome_id::PLAINS,
            Biome::Forest => biome_id::FOREST,
            Biome::BirchForest => biome_id::BIRCH_FOREST,
            Biome::DarkForest => biome_id::DARK_FOREST,
            Biome::Taiga => biome_id::TAIGA,
            Biome::SnowyPlains => biome_id::SNOWY_PLAINS,
            Biome::Desert => biome_id::DESERT,
            Biome::Savanna => biome_id::SAVANNA,
            Biome::Jungle => biome_id::JUNGLE,
            Biome::Swamp => biome_id::SWAMP,
            Biome::MushroomFields => biome_id::MUSHROOM_FIELDS,
            Biome::Mountains => biome_id::WINDSWEPT_HILLS,
            Biome::SnowyMountains => biome_id::SNOWY_SLOPES,
        }
    }

    fn base_height(self) -> f64 {
        match self {
            Biome::Ocean | Biome::FrozenOcean => 43.0,
            Biome::River | Biome::Swamp => 59.0,
            Biome::Beach => 63.0,
            Biome::Plains | Biome::SnowyPlains | Biome::Savanna => 68.0,
            Biome::Forest | Biome::BirchForest | Biome::DarkForest | Biome::Taiga => 71.0,
            Biome::Desert => 69.0,
            Biome::Jungle => 73.0,
            Biome::MushroomFields => 74.0,
            Biome::Mountains | Biome::SnowyMountains => 91.0,
        }
    }

    fn height_amplitude(self) -> f64 {
        match self {
            Biome::Ocean | Biome::FrozenOcean => 11.0,
            Biome::River | Biome::Swamp => 2.0,
            Biome::Beach => 2.0,
            Biome::Plains | Biome::SnowyPlains | Biome::Savanna => 5.0,
            Biome::Forest | Biome::BirchForest | Biome::DarkForest | Biome::Taiga => 8.0,
            Biome::Desert => 6.0,
            Biome::Jungle | Biome::MushroomFields => 10.0,
            Biome::Mountains | Biome::SnowyMountains => 38.0,
        }
    }

    fn soil_depth(self) -> i32 {
        match self {
            Biome::Mountains | Biome::SnowyMountains => 1,
            Biome::Desert | Biome::Beach => 4,
            Biome::Ocean | Biome::FrozenOcean | Biome::River => 3,
            _ => 3,
        }
    }

    fn surface_block(self, y: i32) -> u32 {
        match self {
            Biome::Ocean | Biome::FrozenOcean | Biome::Beach | Biome::River => block::SAND,
            Biome::Taiga | Biome::DarkForest => block::PODZOL,
            Biome::MushroomFields => block::PODZOL,
            Biome::Desert => block::SAND,
            Biome::Mountains => {
                if y >= Self::SNOW_LINE {
                    block::SNOW_BLOCK
                } else if y >= 93 {
                    block::STONE
                } else {
                    block::GRASS_BLOCK
                }
            }
            Biome::SnowyMountains | Biome::SnowyPlains => block::SNOW_BLOCK,
            _ => block::GRASS_BLOCK,
        }
    }

    fn soil_block(self) -> u32 {
        match self {
            Biome::Ocean | Biome::FrozenOcean | Biome::Beach | Biome::River => block::SAND,
            Biome::Desert => block::SANDSTONE,
            Biome::Mountains | Biome::SnowyMountains => block::STONE,
            Biome::Savanna => block::COARSE_DIRT,
            Biome::Swamp => block::DIRT,
            _ => block::DIRT,
        }
    }
}

/// A generated 16 x [`WORLD_HEIGHT`] x 16 column.
///
/// Blocks are stored in wire order (`x` fastest, then `z`, then `y`) so the
/// protocol crate can hand slices straight to the paletted-container encoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedChunk {
    /// Chunk coordinates this column was generated for.
    pub pos: ChunkPos,
    states: Vec<u32>,
    /// Surface biome per `(x, z)`, indexed `z * 16 + x`.
    biomes: Vec<Biome>,
    /// 4×4×96 quart cells in x/z/y order, independent of surface-biome aliases.
    noise_biomes: Option<Vec<biome::BiomeId>>,
    /// Terrain height (topmost solid terrain Y, before features) per `(x, z)`.
    heights: Vec<i32>,
    worldgen_heightmaps: Option<WorldgenHeightmaps>,
    runtime_heightmaps: Option<RuntimeHeightmaps>,
    light: Option<lighting::ChunkLight>,
    block_entities: std::collections::BTreeMap<(usize, i32, usize), block_entity::BlockEntity>,
    feature_block_entities:
        std::collections::BTreeMap<(usize, i32, usize), generation::FeatureBlockEntity>,
    pending_block_entities:
        std::collections::BTreeMap<(usize, i32, usize), block_entity::PendingBlockEntity>,
    entities: Vec<generated_entity::GeneratedEntity>,
    structure_entities: Vec<generation::StructureEntityRequest>,
    structures: structure::mineshaft::region::StructureData,
    postprocessing: Vec<(usize, i32, usize)>,
    tick_requests: Vec<tick_request::TickRequest>,
}

impl GeneratedChunk {
    /// Retained WORLD_SURFACE_WG/OCEAN_FLOOR_WG maps from the native stage boundary.
    pub fn worldgen_heightmaps(&self) -> Option<&WorldgenHeightmaps> {
        self.worldgen_heightmaps.as_ref()
    }

    /// Four first-free runtime maps, maintained from CARVERS (26.2) or TERRAIN (26.3).
    pub fn runtime_heightmaps(&self) -> Option<&RuntimeHeightmaps> {
        self.runtime_heightmaps.as_ref()
    }

    /// Retained native light layers from the shared generation light engine.
    pub fn light(&self) -> Option<&lighting::ChunkLight> {
        self.light.as_ref()
    }

    pub(crate) fn capture_worldgen_heightmaps(&mut self, frozen: bool) {
        self.worldgen_heightmaps = Some(WorldgenHeightmaps::capture(self, frozen));
        if frozen {
            self.runtime_heightmaps = Some(RuntimeHeightmaps::capture(self));
        }
    }

    fn new(pos: ChunkPos) -> Self {
        Self {
            pos,
            states: vec![block::AIR; CHUNK_SIZE * CHUNK_SIZE * WORLD_HEIGHT as usize],
            biomes: vec![Biome::Plains; CHUNK_SIZE * CHUNK_SIZE],
            noise_biomes: None,
            heights: vec![MIN_Y; CHUNK_SIZE * CHUNK_SIZE],
            worldgen_heightmaps: None,
            runtime_heightmaps: None,
            light: None,
            block_entities: std::collections::BTreeMap::new(),
            feature_block_entities: std::collections::BTreeMap::new(),
            pending_block_entities: std::collections::BTreeMap::new(),
            entities: Vec::new(),
            structure_entities: Vec::new(),
            structures: Default::default(),
            postprocessing: Vec::new(),
            tick_requests: Vec::new(),
        }
    }

    #[inline]
    fn index(x: usize, y: i32, z: usize) -> Option<usize> {
        if x >= CHUNK_SIZE || z >= CHUNK_SIZE || !(MIN_Y..=MAX_Y).contains(&y) {
            return None;
        }
        Some((y - MIN_Y) as usize * (CHUNK_SIZE * CHUNK_SIZE) + z * CHUNK_SIZE + x)
    }

    /// Read a block state by chunk-local coordinates.
    #[inline]
    pub fn get(&self, x: usize, y: i32, z: usize) -> Option<u32> {
        Self::index(x, y, z).map(|i| self.states[i])
    }

    /// Write a block state by chunk-local coordinates.
    #[inline]
    pub fn set(&mut self, x: usize, y: i32, z: usize, state: u32) -> bool {
        match Self::index(x, y, z) {
            Some(i) => {
                self.states[i] = state;
                if let Some(heightmaps) = &mut self.worldgen_heightmaps {
                    heightmaps.update(&self.states, x, y, z, state);
                }
                if let Some(heightmaps) = &mut self.runtime_heightmaps {
                    heightmaps.update(&self.states, x, y, z, state);
                }
                if self
                    .block_entities
                    .get(&(x, y, z))
                    .is_some_and(|data| !data.matches_state(state))
                {
                    self.block_entities.remove(&(x, y, z));
                }
                if self
                    .feature_block_entities
                    .get(&(x, y, z))
                    .is_some_and(|data| !data.matches_state(state))
                {
                    self.feature_block_entities.remove(&(x, y, z));
                }
                if self.pending_block_entities.contains_key(&(x, y, z))
                    && !block_entity::has_block_entity(state)
                {
                    self.pending_block_entities.remove(&(x, y, z));
                }
                true
            }
            None => false,
        }
    }

    /// Every block state in wire order (`x`, then `z`, then `y`).
    pub fn states(&self) -> &[u32] {
        &self.states
    }

    pub fn block_entities(
        &self,
    ) -> &std::collections::BTreeMap<(usize, i32, usize), block_entity::BlockEntity> {
        &self.block_entities
    }

    /// Materialized typed entities in addition to `block_entities`.
    pub fn feature_block_entities(
        &self,
    ) -> &std::collections::BTreeMap<(usize, i32, usize), generation::FeatureBlockEntity> {
        &self.feature_block_entities
    }

    /// Saved tags awaiting a lookup. Snapshot/BCC encoding of these is inert;
    /// the retained world's explicit level-save boundary can materialize them.
    pub fn pending_block_entities(
        &self,
    ) -> &std::collections::BTreeMap<(usize, i32, usize), block_entity::PendingBlockEntity> {
        &self.pending_block_entities
    }

    /// Attach generated data only to a compatible block in this chunk.
    pub fn set_block_entity(
        &mut self,
        x: usize,
        y: i32,
        z: usize,
        data: block_entity::BlockEntity,
    ) -> bool {
        if !self
            .get(x, y, z)
            .is_some_and(|state| data.matches_state(state))
        {
            return false;
        }
        self.pending_block_entities.remove(&(x, y, z));
        self.feature_block_entities.remove(&(x, y, z));
        self.block_entities.insert((x, y, z), data);
        true
    }

    pub fn entities(&self) -> &[generated_entity::GeneratedEntity] {
        &self.entities
    }

    /// Pending native structure entity factory/finalization requests.
    pub fn structure_entities(&self) -> &[generation::StructureEntityRequest] {
        &self.structure_entities
    }

    pub fn tick_requests(&self) -> &[tick_request::TickRequest] {
        &self.tick_requests
    }

    /// Unconsumed proto-chunk marks, in insertion order (including duplicates).
    pub fn postprocessing_positions(&self) -> &[(usize, i32, usize)] {
        &self.postprocessing
    }

    /// Retain an unexecuted request in its owning chunk, including duplicates.
    pub fn add_tick_request(&mut self, request: tick_request::TickRequest) -> bool {
        if !request.valid_for(self.pos) {
            return false;
        }
        self.tick_requests.push(request);
        true
    }

    pub fn structures(&self) -> &structure::mineshaft::region::StructureData {
        &self.structures
    }

    /// The surface biome at a chunk-local `(x, z)`.
    pub fn biome_at(&self, x: usize, z: usize) -> Biome {
        *self
            .biomes
            .get(z * CHUNK_SIZE + x)
            .expect("surface biome aliases unavailable in saved chunk data")
    }

    pub fn noise_biome_at(&self, x: usize, y: i32, z: usize) -> biome::BiomeId {
        assert!(x < 16 && z < 16 && (MIN_Y..=MAX_Y).contains(&y));
        self.noise_biomes
            .as_ref()
            .map(|cells| cells[((y - MIN_Y) as usize / 4) * 16 + (z / 4) * 4 + x / 4])
            .unwrap_or_else(|| self.biome_at(x, z).network_id())
    }

    /// The terrain height at a chunk-local `(x, z)` (topmost solid terrain Y).
    pub fn height_at(&self, x: usize, z: usize) -> i32 {
        *self
            .heights
            .get(z * CHUNK_SIZE + x)
            .expect("pre-feature terrain heights unavailable in saved chunk data")
    }

    /// Highest non-air Y at `(x, z)`, or `None` for an empty column.
    pub fn surface_y(&self, x: usize, z: usize) -> Option<i32> {
        (MIN_Y..=MAX_Y)
            .rev()
            .find(|&y| self.get(x, y, z).is_some_and(|state| !is_air(state)))
    }

    /// Only write into air, so features never carve terrain.
    fn set_if_air(&mut self, x: usize, y: i32, z: usize, state: u32) {
        if self.get(x, y, z) == Some(block::AIR) {
            self.set(x, y, z, state);
        }
    }
}

/// Vanilla data/worldgen version selected for a generator instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WorldgenVersion {
    #[default]
    V26_2,
    V26_3,
}

/// Deterministic realistic-terrain generator.
#[derive(Debug, Clone, Copy)]
pub struct WorldGenerator {
    seed: i64,
    version: WorldgenVersion,
    generate_structures: bool,
}

/// Height and biome of one column, computed together.
///
/// See [`WorldGenerator::column`]: producing both at once avoids re-sampling the
/// four climate noise fields, which dominates generation cost otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnInfo {
    /// Topmost solid terrain Y (before features like trees are added).
    pub height: i32,
    /// The surface biome of this column.
    pub biome: Biome,
}

/// Channel seeds hoisted out of the per-block generation loops.
#[derive(Debug, Clone, Copy)]
struct Channels {
    cave_a: i64,
    cave_b: i64,
    /// Diamond, redstone, lapis, gold, iron, coal — same order as `ORE_BANDS`.
    ore: [i64; 6],
}

/// Ore depth bands and noise parameters, richest first.
///
/// `(block, max_y, min_y, scale, threshold)` — a position becomes this ore when
/// its 3D noise sample exceeds `threshold`, so a higher threshold means rarer.
const ORE_BANDS: [(u32, i32, i32, f64, f64); 6] = [
    (block::DIAMOND_ORE, 16, MIN_Y + 5, 7.0, 0.86),
    (block::REDSTONE_ORE, 16, MIN_Y + 5, 8.0, 0.83),
    (block::LAPIS_ORE, 30, MIN_Y + 5, 8.0, 0.85),
    (block::GOLD_ORE, 32, MIN_Y + 5, 9.0, 0.82),
    (block::IRON_ORE, 64, MIN_Y + 5, 10.0, 0.76),
    (block::COAL_ORE, 128, 5, 12.0, 0.74),
];

/// Highest Y any ore can generate at (the top of the coal band).
const MAX_ORE_Y: i32 = 136;

impl WorldGenerator {
    /// A generator for the given world seed (legacy 26.2 worldgen).
    pub fn new(seed: i64) -> Self {
        Self {
            seed,
            version: WorldgenVersion::V26_2,
            generate_structures: true,
        }
    }

    /// A generator backed by the staged 26.3 assets and noise schema.
    pub fn new_26_3(seed: i64) -> Self {
        Self {
            seed,
            version: WorldgenVersion::V26_3,
            generate_structures: true,
        }
    }

    /// Match vanilla's `generate-structures` level setting.
    pub fn with_structures(mut self, enabled: bool) -> Self {
        self.generate_structures = enabled;
        self
    }

    pub fn generates_structures(self) -> bool {
        self.generate_structures
    }

    /// The world seed this generator was built with.
    pub fn seed(self) -> i64 {
        self.seed
    }

    pub fn version(self) -> WorldgenVersion {
        self.version
    }

    pub(crate) fn graph(self) -> Option<&'static VanillaGraph> {
        match self.version {
            WorldgenVersion::V26_2 => VanillaGraph::load(),
            WorldgenVersion::V26_3 => VanillaGraph::load_26_3(),
        }
    }

    /// Derive an independent noise seed for one generation channel.
    ///
    /// `salt` is a small compile-time constant per channel, so this is a single
    /// mix — but it sits inside the per-block loops, and the *callers* that run
    /// per block (caves, ores) hoist it out via [`Self::channels`].
    #[inline]
    fn channel(self, salt: u64) -> i64 {
        splitmix64((self.seed as u64) ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)) as i64
    }

    /// Pre-derived channel seeds for the per-block generation loops.
    ///
    /// Caves and ores are evaluated for every solid block in a column (up to
    /// ~200 per column, 51k per chunk). Deriving their seeds once per chunk
    /// instead of once per sample removes a `splitmix64` from the inner loop.
    fn channels(self) -> Channels {
        Channels {
            cave_a: self.channel(20),
            cave_b: self.channel(21),
            ore: [
                self.channel(30),
                self.channel(31),
                self.channel(32),
                self.channel(33),
                self.channel(34),
                self.channel(35),
            ],
        }
    }

    /// Large-scale land/sea signal: negative is ocean, positive is inland.
    pub fn continent(self, x: i32, z: i32) -> f64 {
        fbm2(self.channel(1), x as f64, z as f64, 320.0, 3, 0.45)
    }

    /// Mountain-vs-lowland signal.
    pub fn erosion(self, x: i32, z: i32) -> f64 {
        fbm2(self.channel(2), x as f64, z as f64, 180.0, 2, 0.5)
    }

    /// Hot/cold signal, used to place desert.
    pub fn temperature(self, x: i32, z: i32) -> f64 {
        fbm2(self.channel(3), x as f64, z as f64, 260.0, 2, 0.5)
    }

    /// Wet/dry signal, used to place forest.
    pub fn humidity(self, x: i32, z: i32) -> f64 {
        fbm2(self.channel(4), x as f64, z as f64, 210.0, 2, 0.5)
    }

    /// River valley signal. Values near zero trace long, narrow channels.
    pub fn river(self, x: i32, z: i32) -> f64 {
        fbm2(self.channel(5), x as f64, z as f64, 190.0, 3, 0.5).abs()
    }

    fn climate_choice(
        self,
        continent: f64,
        erosion: f64,
        temperature: f64,
        humidity: f64,
        river: f64,
    ) -> Biome {
        if continent < -0.16 {
            if temperature < -0.38 {
                Biome::FrozenOcean
            } else if humidity > 0.58 && continent < -0.48 {
                Biome::MushroomFields
            } else {
                Biome::Ocean
            }
        } else if river < 0.035 && continent > -0.08 {
            Biome::River
        } else if continent < -0.06 {
            Biome::Plains
        } else if erosion > 0.38 {
            if temperature < -0.18 {
                Biome::SnowyMountains
            } else {
                Biome::Mountains
            }
        } else if temperature < -0.42 {
            Biome::SnowyPlains
        } else if temperature < -0.18 {
            Biome::Taiga
        } else if temperature > 0.42 && humidity < -0.02 {
            Biome::Desert
        } else if temperature > 0.28 && humidity < 0.16 {
            Biome::Savanna
        } else if temperature > 0.24 && humidity > 0.38 {
            Biome::Jungle
        } else if humidity > 0.48 && erosion < -0.20 {
            Biome::Swamp
        } else if humidity > 0.34 {
            Biome::DarkForest
        } else if humidity > 0.16 {
            if temperature < 0.02 {
                Biome::BirchForest
            } else {
                Biome::Forest
            }
        } else {
            Biome::Plains
        }
    }

    /// The biome at an absolute block column.
    pub fn biome_at(self, x: i32, z: i32, height: i32) -> Biome {
        let c = self.continent(x, z);
        let e = self.erosion(x, z);
        let t = self.temperature(x, z);
        let h = self.humidity(x, z);
        let r = self.river(x, z);
        if height < SEA_LEVEL {
            return if t < -0.38 {
                Biome::FrozenOcean
            } else {
                Biome::Ocean
            };
        }
        if height <= SEA_LEVEL + 2 && c < 0.04 {
            return Biome::Beach;
        }
        self.climate_choice(c, e, t, h, r)
    }

    /// Height and biome for a column, sharing all climate samples.
    pub fn column(self, x: i32, z: i32) -> ColumnInfo {
        let continent = self.continent(x, z);
        let erosion = self.erosion(x, z);
        let temperature = self.temperature(x, z);
        let humidity = self.humidity(x, z);
        let river = self.river(x, z);
        let climate = self.climate_choice(continent, erosion, temperature, humidity, river);
        let height = self.shape_height(x, z, climate, continent);
        let biome = if height < SEA_LEVEL {
            if temperature < -0.38 {
                Biome::FrozenOcean
            } else {
                Biome::Ocean
            }
        } else if height <= SEA_LEVEL + 2 && continent < 0.04 {
            Biome::Beach
        } else {
            climate
        };
        ColumnInfo { height, biome }
    }

    fn climate_biome(self, x: i32, z: i32) -> Biome {
        self.climate_choice(
            self.continent(x, z),
            self.erosion(x, z),
            self.temperature(x, z),
            self.humidity(x, z),
            self.river(x, z),
        )
    }

    /// Terrain surface height at an absolute block column.
    ///
    /// Blends the climate biome's base height with 4 octaves of fractal noise,
    /// then nudges the result toward the ocean floor as the continent signal
    /// goes negative, so coastlines slope instead of forming cliffs.
    pub fn height_at(self, x: i32, z: i32) -> i32 {
        let climate = self.climate_biome(x, z);
        self.shape_height(x, z, climate, self.continent(x, z))
    }

    /// Shape the terrain height for a column whose climate is already known.
    fn shape_height(self, x: i32, z: i32, climate: Biome, continent: f64) -> i32 {
        let relief = fbm2(self.channel(10), x as f64, z as f64, 96.0, 4, 0.5);
        let detail = fbm2(self.channel(11), x as f64, z as f64, 28.0, 2, 0.5);

        let mut height = climate.base_height() + relief * climate.height_amplitude() + detail * 2.5;

        // Continental shelf: dive toward the sea floor offshore.
        if continent < 0.0 {
            height += continent * 46.0;
        }

        // Rivers cut a shallow channel through otherwise dry land.
        if climate == Biome::River {
            height = height.min(SEA_LEVEL as f64 - 3.0);
        }

        // Mountains get a ridged boost so peaks are sharp, not domed.
        if matches!(climate, Biome::Mountains | Biome::SnowyMountains) {
            let ridge = 1.0 - fbm2(self.channel(12), x as f64, z as f64, 140.0, 2, 0.5).abs();
            height += ridge * ridge * 26.0;
        }

        (height.round() as i32).clamp(MIN_SURFACE, MAX_SURFACE)
    }

    /// Whether the solid block at an absolute position is carved into a cave.
    ///
    /// Two independent 3D noise fields are thresholded near zero; where both are
    /// inside the band the block becomes air, which produces intersecting
    /// worm-like tunnels rather than blobs. The band narrows toward the surface
    /// (`ceiling`) so caves never breach the terrain top.
    ///
    /// The second field is only sampled when the first is already inside the
    /// band, which skips it for ~90% of blocks.
    pub fn is_cave(self, x: i32, y: i32, z: i32, surface: i32) -> bool {
        self.is_cave_with(&self.channels(), x, y, z, surface)
    }

    /// [`Self::is_cave`] with the channel seeds already derived.
    fn is_cave_with(self, ch: &Channels, x: i32, y: i32, z: i32, surface: i32) -> bool {
        // Keep a solid crust under the surface and a solid floor above bedrock.
        if y >= surface - 5 || y <= MIN_Y + 4 {
            return false;
        }
        // Tunnels: both fields close to zero.
        let threshold = 0.10;
        let (nx, ny, nz) = (x as f64 / 58.0, y as f64 / 30.0, z as f64 / 58.0);
        if value_noise_3d(ch.cave_a, nx, ny, nz).abs() >= threshold {
            return false;
        }
        if value_noise_3d(ch.cave_b, nx, ny, nz + 91.7).abs() >= threshold {
            return false;
        }
        // Never open a cave straight into open water.
        y < SEA_LEVEL - 2 || y < surface - 8
    }

    /// The ore that replaces stone at an absolute position, if any.
    ///
    /// Each ore has a depth band and a 3D-noise threshold; rarer ores use a
    /// higher threshold and a finer noise scale so they form small pockets.
    /// Checked richest-first so a diamond position is never masked by coal.
    ///
    /// The depth-band test precedes the noise sample, so a surface block costs
    /// six integer comparisons rather than six 3D noise evaluations.
    pub fn ore_at(self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.ore_at_with(&self.channels(), x, y, z)
    }

    /// [`Self::ore_at`] with the channel seeds already derived.
    fn ore_at_with(self, ch: &Channels, x: i32, y: i32, z: i32) -> Option<u32> {
        // Nothing generates above the highest band, which is the common case for
        // most of a column.
        if y > MAX_ORE_Y {
            return None;
        }
        for (i, &(state, max_y, min_y, scale, threshold)) in ORE_BANDS.iter().enumerate() {
            if y > max_y || y < min_y {
                continue;
            }
            let mut chance = threshold;
            // Mountains have the vanilla emerald-like iron enrichment effect.
            if state == block::IRON_ORE && self.erosion(x, z) > 0.35 {
                chance -= 0.08;
            }
            let n = value_noise_3d(
                ch.ore[i],
                x as f64 / scale,
                y as f64 / scale,
                z as f64 / scale,
            );
            if n > chance {
                return Some(state);
            }
        }
        None
    }

    /// Unzoomed biome query used by native structure-start admission.
    pub fn noise_biome_vanilla(self, [x, y, z]: [i32; 3]) -> biome::BiomeId {
        density::clear_density_caches();
        let graph = self.graph().expect("complete vanilla worldgen assets");
        let ctx = density::EvalContext {
            seed: self.seed,
            mode: density::EvaluationMode::Raw,
            v26_3: self.version == WorldgenVersion::V26_3,
            ..Default::default()
        };
        let result =
            graph
                .parameters
                .sampler()
                .find(graph.climate_at(x >> 2, y >> 2, z >> 2, &ctx));
        density::clear_density_caches();
        result
    }

    /// First free WORLD_SURFACE_WG height from the noise column, before surface
    /// rules, carvers and features. Fluids and aquifer barriers count as terrain.
    pub fn base_height_vanilla(self, x: i32, z: i32) -> i32 {
        self.base_height_for_vanilla(feature_world::FeatureHeightmap::WorldSurfaceWg, x, z)
    }

    pub(crate) fn base_height_for_vanilla(
        self,
        kind: feature_world::FeatureHeightmap,
        x: i32,
        z: i32,
    ) -> i32 {
        use feature_world::FeatureHeightmap;
        let predicate: fn(u32) -> bool = match kind {
            FeatureHeightmap::WorldSurfaceWg | FeatureHeightmap::WorldSurface => {
                |state| !is_air(state)
            }
            FeatureHeightmap::OceanFloorWg | FeatureHeightmap::OceanFloor => {
                heightmap::blocks_motion
            }
            _ => panic!("unsupported native base heightmap {kind:?}"),
        };
        density::clear_density_caches();
        let graph = self.graph().expect("complete vanilla worldgen assets");
        let ctx = density::EvalContext {
            seed: self.seed,
            v26_3: self.version == WorldgenVersion::V26_3,
            ..Default::default()
        }
        .with_noise_bounds(x.div_euclid(4) * 4, z.div_euclid(4) * 4, 1);
        let mut aquifer = aquifer::Aquifer::new(self.seed, graph, ctx);
        let result = (MIN_Y..=MAX_Y)
            .rev()
            .find(|&y| {
                let d = density::evaluate(&graph.final_density, x as f64, y as f64, z as f64, &ctx);
                predicate(aquifer.substance(x, y, z, d))
            })
            .map_or(MIN_Y, |y| y + 1);
        density::clear_density_caches();
        result
    }

    /// Density and aquifer filling, before the separately scheduled surface pass.
    #[cfg(test)]
    fn build_noise_column(
        seed: i64,
        graph: &VanillaGraph,
        ctx: &density::EvalContext,
        wx: i32,
        wz: i32,
    ) -> VanillaColumn {
        Self::build_noise_column_with_structures(
            seed,
            graph,
            ctx,
            wx,
            wz,
            &beardifier::Beardifier::default(),
        )
    }

    #[cfg(test)]
    fn build_noise_column_with_structures(
        seed: i64,
        graph: &VanillaGraph,
        ctx: &density::EvalContext,
        wx: i32,
        wz: i32,
        beardifier: &beardifier::Beardifier,
    ) -> VanillaColumn {
        let mut aquifer = aquifer::Aquifer::new(seed, graph, *ctx);
        let ore = ore_vein::OreVeinifier::new(seed);
        Self::build_noise_column_with_materials(graph, ctx, wx, wz, beardifier, &mut aquifer, &ore)
    }

    fn build_noise_column_with_materials(
        graph: &VanillaGraph,
        ctx: &density::EvalContext,
        wx: i32,
        wz: i32,
        beardifier: &beardifier::Beardifier,
        aquifer: &mut aquifer::Aquifer<'_>,
        ore: &ore_vein::OreVeinifier,
    ) -> VanillaColumn {
        Self::build_noise_column_with_signals(
            graph,
            ctx,
            wx,
            wz,
            beardifier,
            aquifer,
            |(x, y, z)| density::evaluate(&graph.final_density, x as f64, y as f64, z as f64, ctx),
            |pos| {
                graph
                    .ore_veins
                    .as_ref()
                    .and_then(|functions| functions.calculate(ore, pos, ctx))
            },
        )
    }

    fn build_noise_column_with_signals(
        graph: &VanillaGraph,
        ctx: &density::EvalContext,
        wx: i32,
        wz: i32,
        beardifier: &beardifier::Beardifier,
        aquifer: &mut aquifer::Aquifer<'_>,
        mut final_density: impl FnMut((i32, i32, i32)) -> f64,
        mut vein_material: impl FnMut((i32, i32, i32)) -> Option<u32>,
    ) -> VanillaColumn {
        let mut top = MIN_Y;
        // Fixed-size scratch avoids two heap allocations per column. The
        // indexed layout and scalar evaluation order are unchanged.
        let mut densities = [0.0f64; WORLD_HEIGHT as usize];
        for y in MIN_Y..=MAX_Y {
            let d = final_density((wx, y, wz)) + beardifier.compute(wx, y, wz);
            densities[(y - MIN_Y) as usize] = d;
            if d > 0.0 {
                top = y;
            }
        }
        let biome_id =
            graph.noise_biome_at(wx.div_euclid(4), top.div_euclid(4), wz.div_euclid(4), ctx);
        let biome = biome_from_id(biome_id);
        let mut states = vec![block::AIR; WORLD_HEIGHT as usize];
        let mut fluid_postprocessing = Vec::new();
        for y in (MIN_Y..=MAX_Y).rev() {
            let density_value = densities[(y - MIN_Y) as usize];
            // Vanilla `NoiseChunk.getInterpolatedState()`: the aquifer returns
            // null (solid) for density > 0 *or* a pressure barrier; anything
            // else is a fluid/air. We encode "solid" as `STONE` and treat every
            // other result as the final block.
            let substance = aquifer.substance(wx, y, wz, density_value);
            let idx = (y - MIN_Y) as usize;
            states[idx] = if substance == block::STONE {
                vein_material((wx, y, wz)).unwrap_or(block::STONE)
            } else {
                substance
            };
            if matches!(substance, block::WATER | block::LAVA)
                && aquifer.should_schedule_fluid_update()
            {
                fluid_postprocessing.push(y);
            }
        }
        VanillaColumn {
            top,
            biome,
            states,
            fluid_postprocessing,
        }
    }

    /// Generate a chunk using the staged vanilla data-driven pipeline.
    ///
    /// Vanilla assets are bundled in the binary. Invalid explicit overrides fail
    /// at initialization instead of silently selecting the prototype generator.
    #[cfg(test)]
    pub(crate) fn generate_chunk_before_features(self, pos: ChunkPos) -> GeneratedChunk {
        let mut chunk = GeneratedChunk::new(pos);
        let graph = self
            .graph()
            .expect("complete vanilla worldgen assets")
            .fork();
        self.generate_biomes(&mut chunk, &graph);
        self.generate_noise(&mut chunk, &graph);
        self.generate_surface(&mut chunk, &graph);
        self.generate_carvers(&mut chunk, &graph);
        chunk
    }

    /// One-shot compatibility entry point. Retain a [`GenerationWorld`] for live
    /// worlds so adjacent requests share writes, source work and coverage.
    #[deprecated(note = "retain GenerationWorld and inspect GenerationResult::coverage")]
    pub fn generate_chunk_vanilla(self, pos: ChunkPos) -> GeneratedChunk {
        let world = match self.version {
            WorldgenVersion::V26_2 => GenerationWorld::new(self.seed),
            WorldgenVersion::V26_3 => GenerationWorld::new_26_3(self.seed),
        };
        world
            .generate_chunk(pos)
            .expect("chunk generation failed")
            .chunk
    }

    /*
    fn decorate_vanilla_old(self, chunk: &mut GeneratedChunk) {
        let base_x = chunk.pos.x * CHUNK_SIZE as i32;
        let base_z = chunk.pos.z * CHUNK_SIZE as i32;
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let wx = base_x + x as i32;
                let wz = base_z + z as i32;
                let y = chunk.height_at(x, z);
                if y < SEA_LEVEL || chunk.get(x, y, z) != Some(block::GRASS_BLOCK) {
                    continue;
                }
                let roll = hash_2d(self.channel(51), wx as i64, wz as i64);
                let biome = chunk.biome_at(x, z);
                let grass_rate = match biome {
                    Biome::Plains => 0.28,
                    Biome::Forest | Biome::BirchForest => 0.20,
                    Biome::DarkForest => 0.16,
                    Biome::Taiga => 0.12,
                    Biome::Jungle => 0.24,
                    Biome::Savanna => 0.18,
                    Biome::Mountains => 0.10,
                    _ => 0.0,
                };
                if roll < grass_rate {
                    chunk.set_if_air(x, y + 1, z, block::SHORT_GRASS);
                } else if matches!(
                    biome,
                    Biome::Forest | Biome::BirchForest | Biome::DarkForest | Biome::Taiga
                ) && roll < grass_rate + 0.08
                {
                    chunk.set_if_air(x, y + 1, z, block::LEAF_LITTER);
                }
            }
        }

        // One jittered origin per 3x3 cell, then a biome-specific placed-feature
        // chance.  All decisions are keyed by absolute seed/position, so chunk
        // generation order cannot change decoration.
        const CELL: i32 = 3;
        for cz in
            (base_z.div_euclid(CELL) - 1)..=((base_z + CHUNK_SIZE as i32 - 1).div_euclid(CELL) + 1)
        {
            for cx in (base_x.div_euclid(CELL) - 1)
                ..=((base_x + CHUNK_SIZE as i32 - 1).div_euclid(CELL) + 1)
            {
                let cell_seed = self.channel(50);
                let ox = (hash_2d(cell_seed, cx as i64, cz as i64) * CELL as f64) as i32;
                let oz = (hash_2d(cell_seed ^ 0x51, cx as i64, cz as i64) * CELL as f64) as i32;
                let wx = cx * CELL + ox;
                let wz = cz * CELL + oz;
                if wx < base_x
                    || wx >= base_x + CHUNK_SIZE as i32
                    || wz < base_z
                    || wz >= base_z + CHUNK_SIZE as i32
                {
                    continue;
                }
                let lx = (wx - base_x) as usize;
                let lz = (wz - base_z) as usize;
                let height = chunk.height_at(lx, lz);
                let biome = chunk.biome_at(lx, lz);
                let density = match biome {
                    Biome::Forest => 0.75,
                    Biome::BirchForest => 0.70,
                    Biome::DarkForest => 0.95,
                    Biome::Taiga => 0.60,
                    Biome::Jungle => 0.80,
                    Biome::Savanna => 0.05,
                    _ => 0.0,
                };
                if density == 0.0
                    || height < SEA_LEVEL
                    || chunk.get(lx, height, lz) != Some(block::GRASS_BLOCK)
                    || hash_2d(self.channel(53), wx as i64, wz as i64) >= density
                {
                    continue;
                }
                let kind = match biome {
                    Biome::BirchForest => features::TreeKind::Birch,
                    Biome::Taiga => features::TreeKind::Spruce,
                    _ => features::TreeKind::Oak,
                };
                // Do not let a tree overwrite terrain or another tree.  The
                // callback remains set-if-air as a second guard for foliage.
                let mut rng = splitmix64(
                    (self.seed as u64)
                        ^ (wx as i64 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        ^ (wz as i64 as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f),
                );
                features::place_tree(
                    &mut rng,
                    &mut |tx, ty, tz, state| {
                        let lx = tx - base_x;
                        let lz = tz - base_z;
                        if (0..CHUNK_SIZE as i32).contains(&lx)
                            && (0..CHUNK_SIZE as i32).contains(&lz)
                        {
                            chunk.set_if_air(lx as usize, ty, lz as usize, state);
                        }
                    },
                    wx,
                    height,
                    wz,
                    kind,
                );
            }
        }
    }
    */

    pub fn cave_density_probe(
        seed: i64,
        x: f64,
        y: f64,
        z: f64,
    ) -> Option<(f64, Option<f64>, Option<f64>, Option<f64>)> {
        let graph = VanillaGraph::load()?;
        let ctx = density::EvalContext {
            seed,
            ..Default::default()
        };
        let eval = |f: &Option<density::DensityFunction>| {
            f.as_ref().map(|v| density::evaluate(v, x, y, z, &ctx))
        };
        Some((
            density::evaluate(&graph.final_density, x, y, z, &ctx),
            eval(&graph.noodle),
            eval(&graph.cave_cheese),
            eval(&graph.entrances),
        ))
    }

    /// Generate one complete chunk deterministically from its position and seed.
    pub fn generate_chunk(self, pos: ChunkPos) -> GeneratedChunk {
        let mut chunk = GeneratedChunk::new(pos);
        let base_x = pos.x * CHUNK_SIZE as i32;
        let base_z = pos.z * CHUNK_SIZE as i32;
        // Channel seeds are derived once, not per noise sample.
        let ch = self.channels();

        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let wx = base_x + x as i32;
                let wz = base_z + z as i32;
                // One shared climate/height evaluation per column.
                let ColumnInfo { height, biome } = self.column(wx, wz);
                chunk.heights[z * CHUNK_SIZE + x] = height;
                chunk.biomes[z * CHUNK_SIZE + x] = biome;
                self.fill_column(&mut chunk, &ch, x, z, wx, wz, height, biome);
            }
        }

        self.decorate(&mut chunk);
        chunk
    }

    /// Fill one column: bedrock, stone/deepslate, ores, caves, soil, surface, water.
    #[allow(clippy::too_many_arguments)]
    fn fill_column(
        self,
        chunk: &mut GeneratedChunk,
        ch: &Channels,
        x: usize,
        z: usize,
        wx: i32,
        wz: i32,
        height: i32,
        biome: Biome,
    ) {
        let submerged = height < SEA_LEVEL;
        let soil_depth = biome.soil_depth();
        // Gravel patches speckle the stone just under the soil.
        let gravel = value_noise_2d(self.channel(40), wx as f64 / 19.0, wz as f64 / 19.0) > 0.62;

        for y in MIN_Y..=height {
            // Bedrock floor: solid bottom layer, then a rough two-block skirt.
            if y == MIN_Y {
                chunk.set(x, y, z, block::BEDROCK);
                continue;
            }
            if y <= MIN_Y + 2
                && hash_2d(self.channel(41), wx as i64 * 7919 + y as i64, wz as i64) > 0.35
            {
                chunk.set(x, y, z, block::BEDROCK);
                continue;
            }

            let depth = height - y;
            let state = if depth < soil_depth.max(1) && y != height {
                // Soil band directly under the surface block.
                if gravel && depth == soil_depth - 1 {
                    block::GRAVEL
                } else {
                    biome.soil_block()
                }
            } else if y == height {
                if submerged {
                    // Ocean floor: sand shallow, gravel deep.
                    if height > SEA_LEVEL - 8 {
                        block::SAND
                    } else {
                        block::GRAVEL
                    }
                } else {
                    biome.surface_block(y)
                }
            } else if y < DEEPSLATE_Y {
                block::DEEPSLATE
            } else {
                block::STONE
            };

            // Caves carve everything except the bedrock skirt.
            if self.is_cave_with(ch, wx, y, wz, height) {
                continue;
            }

            // Ores only replace plain stone/deepslate.
            let state = if state == block::STONE || state == block::DEEPSLATE {
                match self.ore_at_with(ch, wx, y, wz) {
                    Some(ore) => ore,
                    None => state,
                }
            } else {
                state
            };

            chunk.set(x, y, z, state);
        }

        // Water fills every air block from the terrain top up to the water
        // surface. Note `WATER_SURFACE_Y`, not `SEA_LEVEL`: measuring 49 real
        // vanilla chunks showed the highest water block is y=62 while sea level
        // is 63, i.e. water occupies `y < SEA_LEVEL`
        // (`scripts/analyze_fluid_rules.py`).
        if submerged {
            for y in (height + 1)..=WATER_SURFACE_Y {
                chunk.set_if_air(x, y, z, block::WATER);
            }
        }
    }

    /// Place trees and surface plants.
    ///
    /// Trunks are considered for a 2-chunk-wide margin around this chunk so a
    /// canopy that overhangs the border is still written here. Because placement
    /// is a pure hash of the absolute trunk position, both chunks agree on
    /// exactly the same tree without any cross-chunk communication.
    fn decorate(self, chunk: &mut GeneratedChunk) {
        const MARGIN: i32 = 2;
        let base_x = chunk.pos.x * CHUNK_SIZE as i32;
        let base_z = chunk.pos.z * CHUNK_SIZE as i32;

        for dz in -MARGIN..(CHUNK_SIZE as i32 + MARGIN) {
            for dx in -MARGIN..(CHUNK_SIZE as i32 + MARGIN) {
                let wx = base_x + dx;
                let wz = base_z + dz;
                let Some((trunk_y, biome)) = self.tree_at(wx, wz) else {
                    continue;
                };
                self.place_oak(chunk, wx - base_x, trunk_y, wz - base_z, biome, wx, wz);
            }
        }

        // Ground cover only matters inside the chunk itself.
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let wx = base_x + x as i32;
                let wz = base_z + z as i32;
                let height = chunk.height_at(x, z);
                let biome = chunk.biome_at(x, z);
                if height < SEA_LEVEL {
                    continue;
                }
                // The surface may have been carved by a cave: only plant on solid ground.
                if chunk.get(x, height, z) == Some(block::AIR) {
                    continue;
                }
                let roll = hash_2d(self.channel(51), wx as i64, wz as i64);
                match biome {
                    Biome::Plains if roll > 0.72 => {
                        chunk.set_if_air(x, height + 1, z, block::SHORT_GRASS);
                    }
                    Biome::Forest if roll > 0.80 => {
                        chunk.set_if_air(x, height + 1, z, block::SHORT_GRASS);
                    }
                    Biome::Desert if roll > 0.988 => {
                        // Small cactus column.
                        let tall = if roll > 0.995 { 3 } else { 2 };
                        for i in 0..tall {
                            chunk.set_if_air(x, height + 1 + i, z, block::CACTUS);
                        }
                    }
                    Biome::Desert if roll > 0.975 => {
                        chunk.set_if_air(x, height + 1, z, block::DEAD_BUSH);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Whether a tree trunk starts at this absolute column, and on what biome.
    ///
    /// Returns the ground Y the trunk sits on. Density is per-biome; the hash is
    /// position-keyed so the answer never depends on which chunk is asking.
    ///
    /// The cheap position hash is tested **first**: it rejects ~95% of columns
    /// without ever evaluating the (much more expensive) climate noise, which
    /// matters because decoration probes 400 columns per chunk.
    fn tree_at(self, wx: i32, wz: i32) -> Option<(i32, Biome)> {
        let roll = hash_2d(self.channel(50), wx as i64, wz as i64);
        // Cheapest possible early-out: below the loosest per-biome threshold no
        // biome can produce a tree here.
        if roll < 0.945 {
            return None;
        }
        let ColumnInfo { height, biome } = self.column(wx, wz);
        if height < SEA_LEVEL + 1 {
            return None;
        }
        // Forest vegetation is substantially denser than scattered plains trees.
        // The hash remains position-keyed; only the biome-specific placement rate differs.
        let density = match biome {
            Biome::Forest | Biome::DarkForest | Biome::Jungle => 0.84,
            Biome::BirchForest | Biome::Taiga => 0.86,
            Biome::Plains | Biome::Savanna => 0.995,
            _ => return None,
        };
        if roll < density {
            return None;
        }
        Some((height, biome))
    }

    /// Write an oak: 4-6 log trunk plus a 5x5x3 canopy, clipped to the chunk.
    ///
    /// `local_x`/`local_z` may be negative or past 15 — [`GeneratedChunk::set`]
    /// rejects out-of-range writes, which is exactly the clipping we want.
    #[allow(clippy::too_many_arguments)]
    fn place_oak(
        self,
        chunk: &mut GeneratedChunk,
        local_x: i32,
        ground_y: i32,
        local_z: i32,
        biome: Biome,
        wx: i32,
        wz: i32,
    ) {
        let roll = hash_2d(self.channel(52), wx as i64, wz as i64);
        let (log, leaves) = match biome {
            Biome::BirchForest => (block::BIRCH_LOG, block::BIRCH_LEAVES),
            Biome::Taiga => (block::SPRUCE_LOG, block::SPRUCE_LEAVES),
            _ => (block::OAK_LOG, block::OAK_LEAVES),
        };
        let trunk = 4 + (roll * 3.0) as i32; // 4..=6
        let top = ground_y + trunk;
        if top + 2 > MAX_Y {
            return;
        }

        // Canopy: two 5x5 layers around the top, then a 3x3 cap, then a centre tip.
        for (dy, radius) in [(-1i32, 2i32), (0, 2), (1, 1)] {
            let y = top + dy;
            for lz in -radius..=radius {
                for lx in -radius..=radius {
                    // Trim the 5x5 corners so the canopy is round, not square.
                    if radius == 2 && lx.abs() == 2 && lz.abs() == 2 {
                        let corner = hash_2d(
                            self.channel(53),
                            wx as i64 * 31 + lx as i64,
                            wz as i64 * 31 + lz as i64,
                        );
                        if corner < 0.5 {
                            continue;
                        }
                    }
                    self.leaf_with(chunk, local_x + lx, y, local_z + lz, leaves);
                }
            }
        }
        self.leaf(chunk, local_x, top + 2, local_z);

        // Trunk last so it overwrites any leaf that landed in the middle.
        for i in 0..trunk {
            let y = ground_y + 1 + i;
            if local_x < 0
                || local_x >= CHUNK_SIZE as i32
                || local_z < 0
                || local_z >= CHUNK_SIZE as i32
            {
                break;
            }
            chunk.set(local_x as usize, y, local_z as usize, log);
        }
    }

    fn leaf_with(self, chunk: &mut GeneratedChunk, x: i32, y: i32, z: i32, state: u32) {
        if x < 0 || x >= CHUNK_SIZE as i32 || z < 0 || z >= CHUNK_SIZE as i32 {
            return;
        }
        chunk.set_if_air(x as usize, y, z as usize, state);
    }

    fn leaf(self, chunk: &mut GeneratedChunk, x: i32, y: i32, z: i32) {
        self.leaf_with(chunk, x, y, z, block::OAK_LEAVES);
    }

    /// A safe Y to spawn a player at in the given column: one block above the
    /// highest solid terrain, or above sea level when that column is ocean.
    pub fn spawn_y(self, x: i32, z: i32) -> f64 {
        let height = self.height_at(x, z);
        if height < SEA_LEVEL {
            (SEA_LEVEL + 1) as f64
        } else {
            (height + 1) as f64
        }
    }
}

fn biome_from_id(id: biome::BiomeId) -> Biome {
    match id {
        biome::ids::OCEAN => Biome::Ocean,
        biome::ids::FROZEN_OCEAN => Biome::FrozenOcean,
        biome::ids::BEACH => Biome::Beach,
        biome::ids::RIVER => Biome::River,
        biome::ids::DESERT => Biome::Desert,
        biome::ids::SNOWY_PLAINS => Biome::SnowyPlains,
        biome::ids::SNOWY_SLOPES => Biome::SnowyMountains,
        biome::ids::MUSHROOM_FIELDS => Biome::MushroomFields,
        biome::ids::BIRCH_FOREST => Biome::BirchForest,
        biome::ids::DARK_FOREST => Biome::DarkForest,
        biome::ids::FOREST => Biome::Forest,
        _ => Biome::Plains,
    }
}
struct VanillaColumn {
    top: i32,
    biome: Biome,
    states: Vec<u32>,
    fluid_postprocessing: Vec<i32>,
}

pub(crate) struct VanillaGraph {
    parameters: biome::ParameterList,
    data: std::sync::Arc<VanillaGraphData>,
}

impl std::ops::Deref for VanillaGraph {
    type Target = VanillaGraphData;
    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

pub(crate) struct VanillaGraphData {
    pub(crate) final_density: density::DensityFunction,
    disable_mob_generation: bool,
    ore_veins: Option<ore_vein::VeinFunctions>,
    pub(crate) preliminary_surface_level: Option<density::DensityFunction>,
    /// Use the staged 26.3 asset/noise evaluator for this graph.
    pub(crate) v26_3: bool,
    // Exposed in the graph for cave probes and parity diagnostics.  These are
    noodle: Option<density::DensityFunction>,
    cave_cheese: Option<density::DensityFunction>,
    entrances: Option<density::DensityFunction>,
    temperature: Option<density::DensityFunction>,
    humidity: Option<density::DensityFunction>,
    continentalness: Option<density::DensityFunction>,
    erosion: Option<density::DensityFunction>,
    weirdness: Option<density::DensityFunction>,
    depth: Option<density::DensityFunction>,
    surface_rule: Option<surface_rules::SurfaceRule>,
}
impl VanillaGraph {
    fn fork(&self) -> Self {
        Self {
            parameters: biome::ParameterList::new(self.parameters.values().to_vec()),
            data: self.data.clone(),
        }
    }

    fn noise_biome_at(
        &self,
        qx: i32,
        qy: i32,
        qz: i32,
        ctx: &density::EvalContext,
    ) -> biome::BiomeId {
        self.parameters.find(self.climate_at(qx, qy, qz, ctx))
    }

    fn climate_at(&self, qx: i32, qy: i32, qz: i32, ctx: &density::EvalContext) -> [f64; 6] {
        let evaluate = if self.v26_3 {
            density::evaluate_26_3
        } else {
            density::evaluate
        };
        let climate = |f: &Option<density::DensityFunction>| {
            evaluate(
                f.as_ref().expect("climate router function"),
                (qx * 4) as f64,
                (qy * 4) as f64,
                (qz * 4) as f64,
                ctx,
            )
        };
        [
            climate(&self.temperature),
            climate(&self.humidity),
            climate(&self.continentalness),
            climate(&self.erosion),
            climate(&self.depth),
            climate(&self.weirdness),
        ]
    }

    fn load() -> Option<&'static Self> {
        static GRAPH: OnceLock<Option<VanillaGraph>> = OnceLock::new();
        GRAPH.get_or_init(Self::load_uncached).as_ref()
    }

    fn load_26_3() -> Option<&'static Self> {
        static GRAPH: OnceLock<Option<VanillaGraph>> = OnceLock::new();
        GRAPH.get_or_init(Self::load_uncached_26_3).as_ref()
    }

    fn load_uncached_26_3() -> Option<Self> {
        let parameters = if std::env::var_os("BCORE_DATAPACK").is_some() {
            biome::ParameterList::new(
                biome::parse_parameters(
                    &assets::load_26_3("biome_parameters/overworld.json")
                        .expect("26.3 overworld biome parameters"),
                )
                .expect("valid 26.3 biome parameters"),
            )
        } else {
            biome::ParameterList::overworld_26_3()
        };
        let settings_value = assets::load_26_3("noise_settings/overworld.json").ok()?;
        let parse_router = |name: &str| {
            let value = settings_value.get("noise_router")?.get(name)?;
            density::parse_json_26_3(&value.to_string()).ok()
        };
        let final_density = parse_router("final_density")?;
        let preliminary = parse_router("chunk_surface_level");
        Some(Self {
            parameters,
            data: std::sync::Arc::new(VanillaGraphData {
                final_density,
                disable_mob_generation: settings_value["disable_mob_generation"]
                    .as_bool()
                    .unwrap_or(false),
                ore_veins: None,
                preliminary_surface_level: preliminary,
                v26_3: true,
                noodle: None,
                cave_cheese: None,
                entrances: None,
                temperature: parse_router("temperature"),
                humidity: parse_router("vegetation"),
                continentalness: parse_router("continents"),
                erosion: parse_router("erosion"),
                weirdness: parse_router("ridges"),
                depth: parse_router("depth"),
                surface_rule: surface_rules::load_material_rule_26_3("overworld").ok(),
            }),
        })
    }

    fn load_uncached() -> Option<Self> {
        let parameters = if std::env::var_os("BCORE_DATAPACK").is_some() {
            biome::ParameterList::new(
                biome::parse_parameters(
                    &assets::load("biome_parameters/overworld.json")
                        .expect("overworld biome parameters"),
                )
                .expect("valid biome parameters"),
            )
        } else {
            biome::ParameterList::overworld()
        };
        Self::from_sources(&mut assets::load, &mut density::parse_json, parameters)
    }

    fn from_sources(
        load_asset: &mut dyn FnMut(&str) -> Result<serde_json::Value, String>,
        parse_density: &mut dyn FnMut(&str) -> Result<density::DensityFunction, String>,
        parameters: biome::ParameterList,
    ) -> Option<Self> {
        let settings_value = load_asset("noise_settings/overworld.json").ok()?;
        let final_density =
            parse_density(&settings_value["noise_router"]["final_density"].to_string()).ok()?;
        // Climate router entries are inline in vanilla's overworld settings,
        // unlike continents/erosion/ridges which have standalone density files.
        // Keep the router's exact shifted-noise graphs here; treating a missing
        // standalone `overworld/{temperature,humidity}.json` as zero collapses
        // multi-noise biome selection to Plains.
        let mut router_density = |name: &str| {
            settings_value
                .get("noise_router")
                .and_then(|router| router.get(name))
                .and_then(|value| parse_density(&value.to_string()).ok())
        };
        let router_temperature = router_density("temperature");
        let router_humidity = router_density("vegetation");
        let ore_veins = if settings_value["ore_veins_enabled"]
            .as_bool()
            .unwrap_or(false)
        {
            Some(ore_vein::VeinFunctions {
                toggle: router_density("vein_toggle")?,
                ridged: router_density("vein_ridged")?,
                gap: router_density("vein_gap")?,
            })
        } else {
            None
        };
        let surface_rule = settings_value
            .get("surface_rule")
            .map(surface_rules::SurfaceRule::parse);
        let preliminary = settings_value
            .get("noise_router")
            .and_then(|r| r.get("preliminary_surface_level"))
            .cloned()
            .and_then(|v| parse_density(&v.to_string()).ok());
        let mut load = |name: &str| {
            load_asset(&format!("density_function/overworld/{name}.json"))
                .ok()
                .and_then(|value| parse_density(&value.to_string()).ok())
        };
        Some(Self {
            parameters,
            data: std::sync::Arc::new(VanillaGraphData {
                final_density,
                disable_mob_generation: settings_value["disable_mob_generation"].as_bool()?,
                ore_veins,
                preliminary_surface_level: preliminary,
                v26_3: false,
                noodle: load("caves/noodle"),
                cave_cheese: load("sloped_cheese"),
                entrances: load("caves/entrances"),
                temperature: router_temperature,
                humidity: router_humidity,
                continentalness: load("continents"),
                erosion: load("erosion"),
                weirdness: load("ridges"),
                depth: load("depth"),
                surface_rule,
            }),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const SEED: i64 = 1234;

    #[test]
    fn staged_26_3_terrain_runs_pre_feature_stages() {
        let world = GenerationWorld::new_26_3(846692123413862008);
        let result = world
            .generate_to_status(ChunkPos::new(0, 0), generation::ChunkStatus::Terrain)
            .expect("26.3 terrain");
        assert_eq!(result.coverage.layers.len(), 5);
        assert_eq!(
            result.coverage.layers[4].status,
            generation::ChunkStatus::Terrain
        );
        assert!(result.chunk.worldgen_heightmaps().is_some());
        assert!(result.chunk.runtime_heightmaps().is_some());
        assert!(result
            .chunk
            .states()
            .iter()
            .any(|&state| state == block::STONE));
        assert!(result
            .chunk
            .states()
            .iter()
            .any(|&state| state == block::AIR));
        assert!(result.chunk.noise_biomes.is_some());
    }

    #[test]
    fn staged_26_3_biomes_match_native_reference() {
        let seed = 846692123413862008;
        let graph = VanillaGraph::load_26_3().expect("staged 26.3 graph");
        let ctx = density::EvalContext {
            seed,
            ..Default::default()
        };
        let expected = [
            ((0, 16, 0), "minecraft:dripstone_caves"),
            ((1, 8, 1), "minecraft:dripstone_caves"),
            ((4, 16, 4), "minecraft:dripstone_caves"),
            ((16, 4, 16), "minecraft:dripstone_caves"),
            ((64, 8, 64), "minecraft:dripstone_caves"),
            ((-32, 20, -32), "minecraft:dripstone_caves"),
            ((128, 12, 256), "minecraft:old_growth_birch_forest"),
            ((-256, 6, 128), "minecraft:lukewarm_ocean"),
            ((1000, 16, -1000), "minecraft:beach"),
            ((32, 8, -64), "minecraft:dripstone_caves"),
            ((10, 8, -20), "minecraft:dripstone_caves"),
            ((-100, 10, -100), "minecraft:dripstone_caves"),
            ((200, 14, 50), "minecraft:jungle"),
            ((50, 24, -200), "minecraft:wooded_badlands"),
            ((-500, 16, 500), "minecraft:deep_dark"),
            ((300, 4, 300), "minecraft:lush_caves"),
            ((-75, 12, 88), "minecraft:dripstone_caves"),
            ((512, 18, -512), "minecraft:deep_cold_ocean"),
            ((77, 20, 77), "minecraft:sparse_jungle"),
            ((-17, 30, 43), "minecraft:forest"),
        ];
        let mut failures = Vec::new();
        for ((qx, qy, qz), expected) in expected {
            let id = graph.noise_biome_at(qx, qy, qz, &ctx);
            let actual = format!("minecraft:{}", biome::name(id));
            if actual != expected {
                failures.push(format!(
                    "({qx},{qy},{qz}): got {actual} (id {id}), expected {expected}"
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn density_caches_stay_bounded_across_many_chunks() {
        // Generation runs on this test thread, so the thread-local density
        // caches accumulate here and are observable via density_cache_capacity().
        let generator = GenerationWorld::new(SEED);
        for i in 0..12 {
            let _ = generator.generate_chunk(ChunkPos::new(i, i)).unwrap();
        }
        let capacity = crate::density::density_cache_capacity();
        assert!(
            capacity <= 5 * (1 << 18),
            "density caches ballooned to {capacity} buckets"
        );
    }

    #[test]
    #[ignore]
    fn benchmark_vanilla_graph_cache() {
        use std::time::Instant;
        let pos = ChunkPos::new(-34, 3);
        let world = GenerationWorld::new(1234);
        let cold = Instant::now();
        let first = world.generate_chunk(pos).unwrap().chunk;
        let cold_elapsed = cold.elapsed();
        let warm = Instant::now();
        let second = world.generate_chunk(pos).unwrap().chunk;
        let warm_elapsed = warm.elapsed();
        assert_eq!(first, second);
        println!("vanilla graph cache: cold={cold_elapsed:?}, warm={warm_elapsed:?}");
    }
    #[test]
    fn generation_is_deterministic_for_the_same_seed_and_position() {
        let gen = WorldGenerator::new(SEED);
        let a = gen.generate_chunk(ChunkPos::new(-3, 7));
        let b = gen.generate_chunk(ChunkPos::new(-3, 7));
        assert_eq!(a, b, "same seed + position must produce identical blocks");
    }

    #[test]
    fn generation_does_not_depend_on_visit_order() {
        let gen = WorldGenerator::new(SEED);
        // Forward order.
        let forward: Vec<_> = (0..4)
            .map(|i| gen.generate_chunk(ChunkPos::new(i, 1)))
            .collect();
        // Reverse order must yield the same columns.
        let reverse: Vec<_> = (0..4)
            .rev()
            .map(|i| gen.generate_chunk(ChunkPos::new(i, 1)))
            .collect();
        for (i, chunk) in forward.iter().enumerate() {
            let mirror = &reverse[3 - i];
            assert_eq!(chunk, mirror, "chunk {i} changed with visit order");
        }
    }

    #[test]
    fn different_seeds_produce_different_terrain() {
        let a = WorldGenerator::new(1).generate_chunk(ChunkPos::new(0, 0));
        let b = WorldGenerator::new(2).generate_chunk(ChunkPos::new(0, 0));
        assert_ne!(a.states(), b.states());
    }

    #[test]
    fn bedrock_floors_every_column_and_nothing_below() {
        let chunk = WorldGenerator::new(SEED).generate_chunk(ChunkPos::new(5, -2));
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                assert_eq!(
                    chunk.get(x, MIN_Y, z),
                    Some(block::BEDROCK),
                    "y={MIN_Y} must be bedrock at ({x},{z})"
                );
            }
        }
    }

    #[test]
    fn terrain_height_varies_across_the_world() {
        let gen = WorldGenerator::new(SEED);
        let mut heights = Vec::new();
        for cz in -6..6 {
            for cx in -6..6 {
                heights.push(gen.height_at(cx * 16, cz * 16));
            }
        }
        let min = *heights.iter().min().expect("heights");
        let max = *heights.iter().max().expect("heights");
        assert!(
            max - min > 20,
            "terrain should be varied, got range {min}..{max}"
        );
    }

    #[test]
    fn layers_run_surface_soil_stone_downwards() {
        let gen = WorldGenerator::new(SEED);
        let chunk = gen.generate_chunk(ChunkPos::new(2, 3));
        let mut checked = 0;
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let height = chunk.height_at(x, z);
                let biome = chunk.biome_at(x, z);
                if height < SEA_LEVEL || biome == Biome::Mountains {
                    continue; // water column / stone surface handled elsewhere
                }
                // Surface block matches the biome (unless a cave ate it).
                let surface = chunk.get(x, height, z).expect("in range");
                if surface == block::AIR {
                    continue;
                }
                match biome {
                    Biome::Plains | Biome::Forest => {
                        assert_eq!(surface, block::GRASS_BLOCK, "({x},{z}) {biome:?}")
                    }
                    Biome::Desert | Biome::Beach => {
                        assert_eq!(surface, block::SAND, "({x},{z}) {biome:?}")
                    }
                    _ => {}
                }
                // Deep below the soil it must be stone/deepslate/ore, never soil.
                let deep = chunk.get(x, height - 12, z).expect("in range");
                assert_ne!(deep, block::GRASS_BLOCK, "grass at depth ({x},{z})");
                assert_ne!(deep, block::DIRT, "dirt 12 blocks down ({x},{z})");
                checked += 1;
            }
        }
        assert!(checked > 0, "test covered no columns");
    }

    #[test]
    fn soil_sits_directly_under_a_grass_surface() {
        let gen = WorldGenerator::new(SEED);
        let mut found = 0;
        for cz in 0..8 {
            for cx in 0..8 {
                let chunk = gen.generate_chunk(ChunkPos::new(cx, cz));
                for z in 0..CHUNK_SIZE {
                    for x in 0..CHUNK_SIZE {
                        if chunk.biome_at(x, z) != Biome::Plains {
                            continue;
                        }
                        let h = chunk.height_at(x, z);
                        if chunk.get(x, h, z) != Some(block::GRASS_BLOCK) {
                            continue;
                        }
                        let under = chunk.get(x, h - 1, z).expect("in range");
                        assert!(
                            under == block::DIRT || under == block::GRAVEL || under == block::AIR,
                            "under grass at ({x},{z}) of ({cx},{cz}): {under}"
                        );
                        found += 1;
                    }
                }
                if found > 200 {
                    return;
                }
            }
        }
        assert!(found > 0, "no plains grass columns found");
    }

    /// Find a chunk whose centre column is below sea level.
    ///
    /// The continent noise wavelength is 320 blocks, so a search window has to
    /// span several hundred blocks to be sure of crossing a coastline — a 16x16
    /// chunk box around the origin can legitimately be all dry land.
    fn find_ocean_chunk(gen: WorldGenerator) -> ChunkPos {
        for radius in 0..48i32 {
            for cz in -radius..=radius {
                for cx in -radius..=radius {
                    // Only test the ring just added, so the search spirals outwards.
                    if cx.abs() != radius && cz.abs() != radius {
                        continue;
                    }
                    let pos = ChunkPos::new(cx * 2, cz * 2);
                    let (wx, wz) = (pos.x * 16 + 8, pos.z * 16 + 8);
                    if gen.height_at(wx, wz) < SEA_LEVEL - 4 {
                        return pos;
                    }
                }
            }
        }
        panic!("seed {} produced no ocean within 1536 blocks", gen.seed());
    }

    #[test]
    fn water_fills_everything_below_sea_level_in_ocean_columns() {
        let gen = WorldGenerator::new(SEED);
        let pos = find_ocean_chunk(gen);
        let chunk = gen.generate_chunk(pos);
        let mut ocean_columns = 0;
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let height = chunk.height_at(x, z);
                if height >= SEA_LEVEL {
                    continue;
                }
                ocean_columns += 1;
                // Every block from the sea floor up to the water surface is water.
                for y in (height + 1)..=WATER_SURFACE_Y {
                    assert_eq!(
                        chunk.get(x, y, z),
                        Some(block::WATER),
                        "({x},{y},{z}) of chunk {pos:?} should be water"
                    );
                }
                // Water stops below sea level: y=63 is already air.
                assert_eq!(
                    chunk.get(x, SEA_LEVEL, z),
                    Some(block::AIR),
                    "water at sea level {SEA_LEVEL} in ({x},{z}) of {pos:?}; \
                     vanilla's topmost water is {WATER_SURFACE_Y}"
                );
                // The sea floor itself is solid, never water.
                assert_ne!(chunk.get(x, height, z), Some(block::WATER));
                assert_ne!(chunk.get(x, height, z), Some(block::AIR));
                // Ocean columns are biome Ocean.
                assert_eq!(chunk.biome_at(x, z), Biome::Ocean);
            }
        }
        assert!(
            ocean_columns > 0,
            "chunk {pos:?} was picked as ocean but has no submerged column"
        );
    }

    #[test]
    fn water_never_reaches_sea_level_itself() {
        // Regression: the generator originally filled `..=SEA_LEVEL`, putting the
        // ocean surface one block above vanilla's. An end-to-end test caught it.
        let gen = WorldGenerator::new(SEED);
        let pos = find_ocean_chunk(gen);
        let chunk = gen.generate_chunk(pos);
        let mut water_columns = 0;
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                if chunk.get(x, WATER_SURFACE_Y, z) == Some(block::WATER) {
                    water_columns += 1;
                }
                // Nothing at or above sea level may be water, anywhere.
                for y in SEA_LEVEL..=MAX_Y {
                    assert_ne!(
                        chunk.get(x, y, z),
                        Some(block::WATER),
                        "water at y={y}, at/above sea level {SEA_LEVEL}"
                    );
                }
            }
        }
        assert!(
            water_columns > 0,
            "the ocean chunk has no water at the surface height {WATER_SURFACE_Y}"
        );
    }

    #[test]
    fn spawn_y_stands_on_water_surface_over_ocean() {
        let gen = WorldGenerator::new(SEED);
        let pos = find_ocean_chunk(gen);
        let (wx, wz) = (pos.x * 16 + 8, pos.z * 16 + 8);
        let y = gen.spawn_y(wx, wz);
        // Over ocean the player stands on the water surface, not under it.
        assert!(
            y > WATER_SURFACE_Y as f64,
            "spawn y={y} is inside the water (surface {WATER_SURFACE_Y})"
        );
    }

    #[test]
    fn oceans_and_dry_land_both_exist_for_several_seeds() {
        for seed in [SEED, 0, -99, 777] {
            let gen = WorldGenerator::new(seed);
            let mut ocean = 0;
            let mut land = 0;
            // Sample on a coarse grid wide enough to cross the 320-block
            // continent wavelength several times.
            for iz in -24..24i32 {
                for ix in -24..24i32 {
                    if gen.height_at(ix * 64, iz * 64) < SEA_LEVEL {
                        ocean += 1;
                    } else {
                        land += 1;
                    }
                }
            }
            assert!(ocean > 0, "seed {seed} has no ocean");
            assert!(land > 0, "seed {seed} is entirely ocean");
        }
    }

    #[test]
    fn ores_only_appear_inside_their_depth_bands() {
        let gen = WorldGenerator::new(SEED);
        let mut seen: Vec<(u32, i32, i32)> = Vec::new(); // block, min y, max y
        for cz in 0..6 {
            for cx in 0..6 {
                let chunk = gen.generate_chunk(ChunkPos::new(cx, cz));
                for z in 0..CHUNK_SIZE {
                    for x in 0..CHUNK_SIZE {
                        for y in MIN_Y..=MAX_SURFACE {
                            let Some(state) = chunk.get(x, y, z) else {
                                continue;
                            };
                            let ore = matches!(
                                state,
                                block::COAL_ORE
                                    | block::IRON_ORE
                                    | block::GOLD_ORE
                                    | block::DIAMOND_ORE
                                    | block::REDSTONE_ORE
                                    | block::LAPIS_ORE
                            );
                            if !ore {
                                continue;
                            }
                            match seen.iter_mut().find(|(s, _, _)| *s == state) {
                                Some(entry) => {
                                    entry.1 = entry.1.min(y);
                                    entry.2 = entry.2.max(y);
                                }
                                None => seen.push((state, y, y)),
                            }
                        }
                    }
                }
            }
        }
        seen.sort_unstable();
        assert!(!seen.is_empty(), "no ores generated at all");
        for (state, min_y, max_y) in seen {
            let limit = match state {
                block::DIAMOND_ORE | block::REDSTONE_ORE => 16,
                block::LAPIS_ORE => 30,
                block::GOLD_ORE => 32,
                block::IRON_ORE => 64,
                block::COAL_ORE => 128,
                _ => unreachable!("filtered above"),
            };
            assert!(
                max_y <= limit,
                "ore {state} found at y={max_y}, above its {limit} limit"
            );
            assert!(min_y >= MIN_Y, "ore {state} below the world");
        }
    }

    #[test]
    fn diamond_is_rarer_than_coal() {
        let gen = WorldGenerator::new(SEED);
        let mut coal = 0usize;
        let mut diamond = 0usize;
        for cz in 0..4 {
            for cx in 0..4 {
                let chunk = gen.generate_chunk(ChunkPos::new(cx, cz));
                for &state in chunk.states() {
                    match state {
                        block::COAL_ORE => coal += 1,
                        block::DIAMOND_ORE => diamond += 1,
                        _ => {}
                    }
                }
            }
        }
        assert!(coal > 0, "no coal generated");
        assert!(
            coal > diamond,
            "coal {coal} should outnumber diamond {diamond}"
        );
    }

    #[test]
    fn trees_grow_with_logs_under_leaves() {
        let gen = WorldGenerator::new(SEED);
        let mut trunks = 0;
        for cz in 0..10 {
            for cx in 0..10 {
                let chunk = gen.generate_chunk(ChunkPos::new(cx, cz));
                for z in 0..CHUNK_SIZE {
                    for x in 0..CHUNK_SIZE {
                        let h = chunk.height_at(x, z);
                        if chunk.get(x, h + 1, z) != Some(block::OAK_LOG) {
                            continue;
                        }
                        trunks += 1;
                        // Leaves must exist somewhere above the trunk.
                        let has_leaves =
                            (h + 2..h + 10).any(|y| chunk.get(x, y, z) == Some(block::OAK_LEAVES));
                        let capped =
                            (h + 2..h + 10).any(|y| chunk.get(x, y, z) == Some(block::OAK_LOG));
                        assert!(
                            has_leaves || capped,
                            "trunk at ({x},{z}) in ({cx},{cz}) has no canopy"
                        );
                    }
                }
                if trunks > 20 {
                    return;
                }
            }
        }
        assert!(trunks > 0, "no trees generated in 100 chunks");
    }

    #[test]
    fn caves_carve_air_underground_without_breaching_the_surface() {
        let gen = WorldGenerator::new(SEED);
        let mut cave_blocks = 0usize;
        for cz in 0..6 {
            for cx in 0..6 {
                let chunk = gen.generate_chunk(ChunkPos::new(cx, cz));
                for z in 0..CHUNK_SIZE {
                    for x in 0..CHUNK_SIZE {
                        let height = chunk.height_at(x, z);
                        // The 5 blocks under the surface are always solid crust.
                        for y in (height - 4)..=height {
                            if y <= MIN_Y {
                                continue;
                            }
                            assert_ne!(
                                chunk.get(x, y, z),
                                Some(block::AIR),
                                "surface crust breached at ({x},{y},{z}) in ({cx},{cz})"
                            );
                        }
                        for y in (MIN_Y + 5)..(height - 5) {
                            if chunk.get(x, y, z) == Some(block::AIR) {
                                cave_blocks += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(cave_blocks > 0, "no caves carved in 36 chunks");
    }

    #[test]
    fn every_biome_kind_appears_somewhere() {
        let gen = WorldGenerator::new(SEED);
        let mut found: Vec<Biome> = Vec::new();
        for cz in -20..20 {
            for cx in -20..20 {
                let h = gen.height_at(cx * 16, cz * 16);
                let biome = gen.biome_at(cx * 16, cz * 16, h);
                if !found.contains(&biome) {
                    found.push(biome);
                }
            }
        }
        found.sort_unstable();
        // Ocean, plains, forest and mountains must all show up; desert/beach are
        // climate-dependent and checked separately below.
        for want in [Biome::Ocean, Biome::Plains, Biome::Forest, Biome::Mountains] {
            assert!(
                found.contains(&want),
                "biome {want:?} never generated: {found:?}"
            );
        }
    }

    #[test]
    fn biome_network_ids_are_the_registry_values() {
        assert_eq!(Biome::Plains.network_id(), 40);
        assert_eq!(Biome::Forest.network_id(), 21);
        assert_eq!(Biome::Desert.network_id(), 14);
        assert_eq!(Biome::Ocean.network_id(), 35);
        assert_eq!(Biome::Beach.network_id(), 3);
        assert_eq!(Biome::Mountains.network_id(), 63);
    }

    #[test]
    fn chunk_borders_line_up_between_neighbours() {
        let gen = WorldGenerator::new(SEED);
        let left = gen.generate_chunk(ChunkPos::new(0, 0));
        let right = gen.generate_chunk(ChunkPos::new(1, 0));
        // The generator is column-pure, so the height at x=16 of chunk 0's
        // right neighbour equals the height computed for x=0 of chunk 1.
        for z in 0..CHUNK_SIZE {
            assert_eq!(
                gen.height_at(16, z as i32),
                right.height_at(0, z),
                "height mismatch at border z={z}"
            );
            assert_eq!(
                left.height_at(15, z),
                gen.height_at(15, z as i32),
                "height mismatch inside left chunk z={z}"
            );
        }
    }

    #[test]
    fn spawn_y_is_above_the_ground() {
        let gen = WorldGenerator::new(SEED);
        for (x, z) in [(0, 0), (100, -250), (-777, 512)] {
            let y = gen.spawn_y(x, z);
            let height = gen.height_at(x, z);
            assert!(
                y > height as f64 || height < SEA_LEVEL,
                "spawn {y} vs height {height}"
            );
            assert!(y >= (SEA_LEVEL + 1) as f64 || height >= SEA_LEVEL);
        }
    }

    #[test]
    fn heights_stay_inside_the_generator_band() {
        let gen = WorldGenerator::new(SEED);
        for cz in -12..12 {
            for cx in -12..12 {
                let h = gen.height_at(cx * 13, cz * 13);
                assert!(
                    (MIN_SURFACE..=MAX_SURFACE).contains(&h),
                    "height {h} outside {MIN_SURFACE}..={MAX_SURFACE}"
                );
            }
        }
    }
}
