//! Deferred loot and atomic menu transfers on the retained Level block entity.
use bcore_core::{BlockPos, ChunkPos};

use super::full::{block_entity_error, core_block_entity_tag};
use super::{FeatureBlockEntity, GenerationError, GenerationState, GenerationWorld, LevelAccess};
use crate::block_entity::{
    BlockEntity, ChestInventory, ChestKind, ChestSlots, MaterializedBlockEntity,
};
use crate::feature_world::{FeatureError, Pos};
use crate::loot::{self, FillOutcome, ItemStack, LootContext, LootEngine, LootRng, LootWorld};
use crate::structure::template::{Nbt, TemplateBlockEntity};
use crate::structure::template_pool::StructureAssets;
use crate::{GeneratedChunk, WorldgenVersion};

type LocalPos = (usize, i32, usize);
const BOUNDARY: &str = "chest unpack";

mod edit;
mod layout;
mod state;
pub use layout::ChestLayout;
pub use state::{ChestEdit, ChestPlacement};

fn local(pos: BlockPos) -> LocalPos {
    let (x, y, z) = pos.local();
    (x as usize, y, z as usize)
}

fn supported_table(engine: &LootEngine, key: &str) -> bool {
    key.starts_with("minecraft:chests/") && engine.table(key).is_ok_and(|t| !t.is_missing())
}

fn standard_chest(entity: &FeatureBlockEntity) -> bool {
    let tag = &entity.full_data;
    ["lock", "Lock", "CustomName", "custom_name"]
        .iter()
        .all(|field| tag.get(*field).is_none())
        && tag
            .get("components")
            .is_none_or(|value| value.as_object().is_some_and(|fields| fields.is_empty()))
}

impl GenerationWorld {
    /// Access an existing, single chest on a converted level chunk. This is the
    /// null-player lazy-inventory boundary, not player menu/access validation.
    /// Missing/non-chest positions return None. It schedules no generation.
    /// A pending key is consumed once; subsequent reads consume no random values.
    pub fn unpack_chest(
        &self,
        pos: ChunkPos,
        local: LocalPos,
    ) -> Result<Option<ChestInventory>, GenerationError> {
        let engine = LootEngine::vanilla_for(self.version()).map_err(|e| loot_error(pos, e))?;
        self.access_chest(pos, local, engine, |inventory, world, origin| {
            inventory.unpack_with_context(
                engine,
                LootContext::CHEST.with_location(Some(center(origin)), world),
            )
        })
    }

    /// The caller owns selection/persistence of this source. It is used exactly
    /// as supplied, without reseeding from the chest or selecting a world sequence.
    /// No-key access neither validates the context nor advances the source.
    /// The location and loaded-world lookup come from the canonical chest owner.
    /// Do not reenter this world from the source while the generation lock is held.
    pub fn unpack_chest_with_rng(
        &self,
        pos: ChunkPos,
        local: LocalPos,
        context: LootContext<'_>,
        rng: &mut dyn LootRng,
    ) -> Result<Option<ChestInventory>, GenerationError> {
        let engine = LootEngine::vanilla_for(self.version()).map_err(|e| loot_error(pos, e))?;
        self.access_chest(pos, local, engine, |inventory, world, origin| {
            inventory.unpack_with_rng(
                engine,
                context.with_location(Some(center(origin)), world),
                rng,
            )
        })
    }

    fn access_chest(
        &self,
        pos: ChunkPos,
        local: LocalPos,
        engine: &LootEngine,
        unpack: impl FnOnce(
            &mut ChestInventory,
            &dyn LootWorld,
            Pos,
        ) -> loot::Result<Option<FillOutcome>>,
    ) -> Result<Option<ChestInventory>, GenerationError> {
        let mut access = self.level_access()?;
        let Some(mut member) = ChestMember::load(&access.state, pos, local, engine, true)? else {
            return Ok(None);
        };
        if self.generator.version() == crate::WorldgenVersion::V26_3 {
            if let Some(key) = member.inventory.loot_table() {
                if !supported_table(engine, key) {
                    return Err(loot_error(
                        pos,
                        loot::LootError::Unsupported {
                            path: key.into(),
                            kind: "26.3 chest table".into(),
                        },
                    ));
                }
            }
        }
        let had_key = member.inventory.loot_table().is_some();
        let result = unpack(&mut member.inventory, &access.loot_world(), member.origin);
        let consumed = had_key && member.inventory.loot_table().is_none();
        if consumed || (result.is_ok() && member.pending) {
            member.prepare()?.apply(&mut access.state);
        }
        result.map_err(|e| loot_error(pos, e))?;
        Ok(Some(member.inventory))
    }
}

impl LevelAccess<'_> {
    fn chest_catalog(&self, pos: ChunkPos) -> Result<&'static LootEngine, GenerationError> {
        LootEngine::vanilla_for(self.generator.version()).map_err(|e| loot_error(pos, e))
    }

    fn loot_world(&self) -> ChestLootWorld<'_> {
        ChestLootWorld {
            state: &self.state,
            zoom: crate::biome_zoom::BiomeZoom::new(self.generator.seed()),
        }
    }

    /// Single-chest compatibility API. Never open one half of a paired window.
    pub fn open_chest(
        &mut self,
        pos: BlockPos,
        spectator: bool,
        changed: impl FnOnce(),
    ) -> Result<Option<ChestInventory>, GenerationError> {
        self.state.level(pos.chunk())?;
        let result =
            self.open_chest_menu(ChestLayout::single(pos), spectator, |_| true, |_| changed())?;
        Ok(result.and_then(|mut inventories| inventories.pop()))
    }

    /// Compare the whole inventory including component patches. A stale menu
    /// cannot overwrite another viewer's transfer or initiate another fill.
    pub fn replace_chest_slots(
        &mut self,
        pos: BlockPos,
        expected: &ChestSlots,
        slots: ChestSlots,
    ) -> Result<bool, GenerationError> {
        self.state.level(pos.chunk())?;
        self.replace_chest_menu(ChestLayout::single(pos), expected, &slots, |_| {})
    }

    fn menu_members(
        &self,
        layout: ChestLayout,
        engine: &LootEngine,
    ) -> Result<Option<Vec<ChestMember>>, GenerationError> {
        if self.chest_layout(layout.first(), |_| false) != Some(layout) {
            return Ok(None);
        }
        let mut members = Vec::with_capacity(2);
        for p in layout.positions() {
            let Some(member) = ChestMember::load(&self.state, p.chunk(), local(p), engine, false)?
            else {
                return Ok(None);
            };
            if !standard_chest(&member.entity) {
                return Ok(None);
            }
            members.push(member);
        }
        Ok(Some(members))
    }

    /// Check both inventories before the first draw. Each half uses its own
    /// loaded biome, location and retained seed. The caller checks lids and reach.
    pub fn open_chest_menu(
        &mut self,
        layout: ChestLayout,
        spectator: bool,
        admitted: impl Fn(&ItemStack) -> bool,
        changed: impl FnOnce(&[ChunkPos]),
    ) -> Result<Option<Vec<ChestInventory>>, GenerationError> {
        let engine = self.chest_catalog(layout.first().chunk())?;
        let Some(mut members) = self.menu_members(layout, engine)? else {
            return Ok(None);
        };
        let world = self.loot_world();
        for member in &members {
            if !member.can_unpack(engine, &world, spectator)
                || !member.inventory.slots().iter().flatten().all(&admitted)
            {
                return Ok(None);
            }
        }
        let mut writes = Vec::new();
        let mut failure = None;
        for member in &mut members {
            let had_key = member.inventory.loot_table().is_some();
            let result = member.inventory.unpack_with_context(
                engine,
                LootContext::CHEST.with_location(Some(center(member.origin)), &world),
            );
            // Even a failed evaluation can consume a key. Do not reroll it on retry.
            if (had_key && member.inventory.loot_table().is_none())
                || (member.pending && result.is_ok())
            {
                writes.push(member.prepare()?);
            }
            if let Err(error) = result {
                failure = Some(loot_error(member.chunk, error));
                break;
            }
        }
        self.apply_chests(writes, changed);
        if let Some(error) = failure {
            return Err(error);
        }
        if members
            .iter()
            .any(|m| !m.inventory.slots().iter().flatten().all(&admitted))
        {
            return Ok(None);
        }
        Ok(Some(members.into_iter().map(|m| m.inventory).collect()))
    }

    /// Validate all source slots, including those in an unchanged half. No
    /// canonical write occurs until all replacement NBT has been constructed.
    pub fn replace_chest_menu(
        &mut self,
        layout: ChestLayout,
        expected: &[Option<ItemStack>],
        slots: &[Option<ItemStack>],
        changed: impl FnOnce(&[ChunkPos]),
    ) -> Result<bool, GenerationError> {
        if expected.len() != layout.slot_count()
            || slots.len() != expected.len()
            || slots == expected
            || slots
                .iter()
                .flatten()
                .any(|s| s.is_empty() || s.count() > s.max_stack_size())
        {
            return Ok(false);
        }
        let engine = self.chest_catalog(layout.first().chunk())?;
        let Some(members) = self.menu_members(layout, engine)? else {
            return Ok(false);
        };
        let mut writes = Vec::new();
        for ((mut member, before), after) in members
            .into_iter()
            .zip(expected.chunks_exact(27))
            .zip(slots.chunks_exact(27))
        {
            if member.inventory.loot_table().is_some() || member.inventory.slots() != before {
                return Ok(false);
            }
            if after != before {
                let slots = std::array::from_fn(|i| after[i].clone());
                member.inventory =
                    ChestInventory::with_slots(engine, slots, None, member.inventory.loot_seed())
                        .map_err(|e| loot_error(member.chunk, e))?;
                writes.push(member.prepare()?);
            }
        }
        self.apply_chests(writes, changed);
        Ok(true)
    }

    fn apply_chests(&mut self, writes: Vec<ChestWrite>, changed: impl FnOnce(&[ChunkPos])) {
        if writes.is_empty() {
            return;
        }
        let mut chunks = Vec::with_capacity(writes.len());
        for write in writes {
            if chunks.last() != Some(&write.chunk) {
                chunks.push(write.chunk);
            }
            write.apply(&mut self.state);
        }
        changed(&chunks);
    }
}

struct ChestMember {
    chunk: ChunkPos,
    local: LocalPos,
    origin: Pos,
    block_state: u32,
    entity: FeatureBlockEntity,
    inventory: ChestInventory,
    pending: bool,
    was_core: bool,
}

impl ChestMember {
    fn can_unpack(&self, engine: &LootEngine, world: &ChestLootWorld<'_>, spectator: bool) -> bool {
        self.inventory.loot_table().is_none_or(|key| {
            !spectator
                && self.inventory.loot_seed() != 0
                && supported_table(engine, key)
                && (key != "minecraft:chests/abandoned_mineshaft"
                    || matches!(world.biome_if_loaded(self.origin.into()), Ok(Some(_))))
        })
    }

    fn load(
        state: &GenerationState,
        pos: ChunkPos,
        local: LocalPos,
        engine: &LootEngine,
        single_only: bool,
    ) -> Result<Option<Self>, GenerationError> {
        state.level(pos)?;
        let Some(chunk) = state.region.owned_chunk_ref(pos) else {
            return Ok(None);
        };
        let Some((entity, block_state, origin, was_core)) =
            load_entity(&chunk, local, single_only, state.region.version())
                .map_err(|e| block_entity_error(pos, BOUNDARY, e))?
        else {
            return Ok(None);
        };
        let kind = ChestKind::from_state(block_state).expect("validated chest state");
        let inventory = read_inventory(engine, &entity, kind).map_err(|e| loot_error(pos, e))?;
        Ok(Some(Self {
            chunk: pos,
            local,
            origin,
            block_state,
            entity,
            inventory,
            pending: chunk.pending_block_entities.contains_key(&local),
            was_core,
        }))
    }

    fn prepare(&self) -> Result<ChestWrite, GenerationError> {
        let entity = write_inventory(&self.entity, self.block_state, self.origin, &self.inventory)
            .map_err(|e| block_entity_error(self.chunk, BOUNDARY, e))?;
        Ok(ChestWrite {
            chunk: self.chunk,
            local: self.local,
            entity,
            was_core: self.was_core,
        })
    }
}

struct ChestWrite {
    chunk: ChunkPos,
    local: LocalPos,
    entity: FeatureBlockEntity,
    was_core: bool,
}

impl ChestWrite {
    fn apply(self, state: &mut GenerationState) {
        let pos = self.chunk;
        let chunk = state.region.owned_chunk_mut(pos);
        chunk.pending_block_entities.remove(&self.local);
        chunk.block_entities.remove(&self.local);
        chunk.feature_block_entities.insert(self.local, self.entity);
        if self.was_core {
            state
                .level_mut(pos)
                .retained_proto
                .promote_core_member(self.local);
        }
    }
}

fn center((x, y, z): Pos) -> [f64; 3] {
    [x, y, z].map(|value| f64::from(value) + 0.5)
}

struct ChestLootWorld<'a> {
    state: &'a GenerationState,
    zoom: crate::biome_zoom::BiomeZoom,
}

impl LootWorld for ChestLootWorld<'_> {
    fn biome_if_loaded(&self, [x, y, z]: [i32; 3]) -> loot::Result<Option<u32>> {
        if self.state.level(ChunkPos::new(x >> 4, z >> 4)).is_err() {
            return Ok(None);
        }
        let (qx, qy, qz) = self.zoom.quart_at((x, y, z));
        let owner = ChunkPos::new(qx >> 2, qz >> 2);
        let chunk =
            self.state
                .region
                .owned_chunk_ref(owner)
                .ok_or(loot::LootError::UnsupportedContext(
                    "loaded-world noise-biome owner",
                ))?;
        let y = qy.clamp(crate::MIN_Y >> 2, crate::MAX_Y >> 2) * 4;
        let cells = chunk
            .noise_biomes
            .as_ref()
            .ok_or(loot::LootError::UnsupportedContext(
                "loaded-world quart biomes",
            ))?;
        let index =
            ((y - crate::MIN_Y) as usize / 4) * 16 + (qz & 3) as usize * 4 + (qx & 3) as usize;
        Ok(Some(cells[index]))
    }
}

fn load_entity(
    chunk: &GeneratedChunk,
    (x, y, z): LocalPos,
    single_only: bool,
    version: WorldgenVersion,
) -> Result<Option<(FeatureBlockEntity, u32, Pos, bool)>, FeatureError> {
    let Some(state) = chunk.get(x, y, z) else {
        return Ok(None);
    };
    let Some(kind) = ChestKind::from_state(state) else {
        return Ok(None);
    };
    if single_only && kind != ChestKind::Normal {
        return Ok(None);
    }
    let blocks = &StructureAssets::bundled().blocks;
    if single_only && blocks.state(state)?.properties["type"] != "single" {
        return Err(FeatureError::Unsupported(
            "single-chest unpack requires a single state".into(),
        ));
    }
    let pos = (chunk.pos.x * 16 + x as i32, y, chunk.pos.z * 16 + z as i32);
    let local = (x, y, z);
    let was_core = chunk.block_entities.contains_key(&local);
    let entity = if let Some(entity) = chunk.block_entities.get(&local) {
        if kind != ChestKind::Normal || !matches!(entity, BlockEntity::DungeonChest { .. }) {
            return Err(FeatureError::InvalidConfig(
                "non-chest entity on chest state".into(),
            ));
        }
        let template =
            TemplateBlockEntity::from_load(blocks, state, pos, core_block_entity_tag(entity, pos))?;
        FeatureBlockEntity::from_template(&template)?
    } else if let Some(entity) = chunk.feature_block_entities.get(&local) {
        if !entity.valid_for(state, pos) {
            return Err(FeatureError::InvalidConfig(
                "invalid live chest payload".into(),
            ));
        }
        entity.clone()
    } else if let Some(pending) = chunk.pending_block_entities.get(&local) {
        match pending.materialize_for(version, state, pos)? {
            MaterializedBlockEntity::Feature(entity) => entity,
            _ => {
                return Err(FeatureError::InvalidConfig(
                    "non-chest pending payload".into(),
                ))
            }
        }
    } else {
        return Ok(None);
    };
    Ok(Some((entity, state, pos, was_core)))
}

fn read_inventory(
    engine: &LootEngine,
    entity: &FeatureBlockEntity,
    kind: ChestKind,
) -> loot::Result<ChestInventory> {
    let nbt = entity.full_nbt().map_err(invalid_payload)?;
    let mut inventory = ChestInventory::from_nbt_for(engine, &nbt, kind)?;
    if let Some(load) = &entity.template_load_data {
        let load = Nbt::from_typed_json(load).map_err(invalid_payload)?;
        match load.get("LootTableSeed") {
            Some(Nbt::Long(seed)) => inventory.restore_retained_seed(*seed),
            None => {}
            Some(_) => return Err(invalid_payload("LootTableSeed must be Long")),
        }
    }
    Ok(inventory)
}

fn write_inventory(
    entity: &FeatureBlockEntity,
    state: u32,
    pos: Pos,
    inventory: &ChestInventory,
) -> Result<FeatureBlockEntity, FeatureError> {
    let mut load = entity.full_nbt()?;
    inventory
        .write_nbt_for(
            &mut load,
            ChestKind::from_state(state).expect("validated chest state"),
        )
        .map_err(|error| FeatureError::Unsupported(error.to_string()))?;
    let fields = load.compound_mut()?;
    fields.remove("keepPacked");
    // TemplateBlockEntity's full save omits this field when there is no table.
    // Retain it only in the runtime load payload, not in the native saved tag.
    if inventory.loot_seed() != 0 {
        fields.insert("LootTableSeed".into(), Nbt::Long(inventory.loot_seed()));
    }
    let template =
        TemplateBlockEntity::from_load(&StructureAssets::bundled().blocks, state, pos, load)?;
    FeatureBlockEntity::from_template(&template)
}

fn invalid_payload(error: impl std::fmt::Display) -> loot::LootError {
    loot::LootError::InvalidData {
        path: "chest payload".into(),
        message: error.to_string(),
    }
}

fn loot_error(pos: ChunkPos, error: loot::LootError) -> GenerationError {
    GenerationError::BlockEntityFailed {
        pos,
        boundary: BOUNDARY,
        detail: error.to_string(),
    }
}

#[cfg(test)]
#[path = "chest_tests.rs"]
mod tests;
