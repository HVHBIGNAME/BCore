//! The item list moves between chunks. Its journal entry covers the whole list,
//! including a transition to empty, in the same revision as slots and terrain.
use std::collections::BTreeSet;
use std::io;

use bcore_worldgen::loot::ItemStack;
use bcore_worldgen::structure::template::Nbt;

use super::{Drop, Drops, DROP_LIMIT, ITEM_LIFETIME};
use crate::blocks::profile::{
    compound_list, doubles, identity, invalid, uuid_tag, vector, Fields, Tags,
};
use crate::blocks::stack::{read_stack, stack_tag};
use crate::chunk_store::ChunkStoreVersion;
use crate::entity::{self, ItemEntity, Position};
use crate::nbt::file;
use crate::world_state::{World, WorldError};

const MOTION_SAVE_INTERVAL: u16 = 200;

/// The save thread only receives item data. In particular it cannot allocate a
/// runtime ID while checking an old file or replaying a committed transaction.
#[derive(Default)]
pub(crate) struct DropSnapshot(Vec<SavedItem>);

struct SavedItem {
    uuid: [u8; 16],
    position: Position,
    motion: [f64; 3],
    age: i16,
    delay: u8,
    grounded: bool,
    fall: f64,
    stack: ItemStack,
}

impl SavedItem {
    fn capture(item: &Drop) -> Self {
        Self {
            uuid: item.uuid,
            position: item.entity.position,
            motion: item.motion,
            age: item.entity.age,
            delay: item.delay,
            grounded: item.grounded,
            fall: item.fall,
            stack: item.stack.clone(),
        }
    }

    fn spawn(self) -> Drop {
        let mut entity = ItemEntity::new(entity::next_runtime_id(), self.position);
        entity.age = self.age;
        Drop {
            entity,
            uuid: self.uuid,
            stack: self.stack,
            motion: self.motion,
            delay: self.delay,
            grounded: self.grounded,
            fall: self.fall,
            // The native tick counter and tracking clients are session-local.
            ticks: 0,
            waiting_for_chunk: true,
            viewers: Default::default(),
        }
    }

    fn tag(&self) -> io::Result<Nbt> {
        let Position { x, y, z } = self.position;
        Ok(Nbt::Compound(Fields::from([
            ("id".into(), Nbt::String("minecraft:item".into())),
            ("UUID".into(), uuid_tag(self.uuid)),
            ("Pos".into(), doubles([x, y, z])),
            ("Motion".into(), doubles(self.motion)),
            ("OnGround".into(), Nbt::Byte(self.grounded.into())),
            ("fall_distance".into(), Nbt::Double(self.fall)),
            ("Age".into(), Nbt::Short(self.age)),
            ("PickupDelay".into(), Nbt::Short(self.delay.into())),
            ("Item".into(), stack_tag(&self.stack)?),
            ("Air".into(), Nbt::Short(300)),
            ("Health".into(), Nbt::Short(5)),
            ("Fire".into(), Nbt::Short(0)),
            ("PortalCooldown".into(), Nbt::Int(0)),
            ("Invulnerable".into(), Nbt::Byte(0)),
            (
                "Rotation".into(),
                Nbt::List {
                    element_type: 5,
                    values: vec![Nbt::Float(0.); 2],
                },
            ),
        ])))
    }

    fn read(tag: &Nbt) -> io::Result<Self> {
        let fields = tag
            .compound()
            .map_err(|_| invalid("expected item entity compound"))?;
        let Nbt::IntArray(words) = fields.required("UUID")? else {
            return Err(invalid("expected item UUID"));
        };
        let mut uuid = [0; 16];
        if words.len() != 4 {
            return Err(invalid("invalid item UUID length"));
        }
        for (dst, word) in uuid.chunks_exact_mut(4).zip(words) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
        let [x, y, z] = vector(fields.required("Pos")?)?;
        let motion = vector(fields.required("Motion")?)?;
        let age = fields.short("Age")? as i16;
        let delay = fields.short("PickupDelay")?;
        let fall = fields.double("fall_distance")?;
        if uuid[6] >> 4 != 4
            || uuid[8] >> 6 != 2
            || !crate::world::valid_position([x, y, z])
            || y < super::VOID_Y
            || motion.iter().any(|v| !v.is_finite() || v.abs() > 4.)
            || !(0..ITEM_LIFETIME).contains(&age)
            || !(0..=40).contains(&delay)
            || !(0.0..=40_000_001.).contains(&fall)
        {
            return Err(invalid(
                "invalid item identity, position, velocity or timer",
            ));
        }
        let saved = Self {
            uuid,
            position: Position { x, y, z },
            motion,
            age,
            delay: delay as u8,
            grounded: fields.boolean("OnGround")?,
            fall,
            stack: read_stack(fields.required("Item")?)?,
        };
        if saved.tag()? != *tag {
            return Err(invalid("unsupported or noncanonical dropped item"));
        }
        Ok(saved)
    }
}

impl DropSnapshot {
    pub(crate) fn encode(&self, version: ChunkStoreVersion, seed: i64) -> io::Result<Vec<u8>> {
        let values = self
            .0
            .iter()
            .map(SavedItem::tag)
            .collect::<io::Result<Vec<_>>>()?;
        file::encode(&Nbt::Compound(Fields::from([
            ("DataVersion".into(), Nbt::Int(version.data_version())),
            ("bcore".into(), Nbt::Compound(identity(version, seed))),
            (
                "Entities".into(),
                Nbt::List {
                    element_type: if values.is_empty() { 0 } else { 10 },
                    values,
                },
            ),
        ])))
    }

    pub(crate) fn decode(bytes: &[u8], version: ChunkStoreVersion, seed: i64) -> io::Result<Self> {
        let raw = file::read(bytes)?;
        let root = raw
            .compound()
            .map_err(|_| invalid("expected item list root"))?;
        let rows = compound_list(root.required("Entities")?)?;
        if root.len() != 3
            || root.int("DataVersion")? != version.data_version()
            || *root.required("bcore")? != Nbt::Compound(identity(version, seed))
            || rows.len() > DROP_LIMIT
        {
            return Err(invalid("dropped item count or world mismatch"));
        }
        let mut seen = BTreeSet::new();
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let item = SavedItem::read(row)?;
            if !seen.insert(item.uuid) {
                return Err(invalid("duplicate dropped item UUID"));
            }
            items.push(item);
        }
        Ok(Self(items))
    }
}

impl Drops {
    pub(in crate::blocks) fn load(world: &World) -> Result<Self, WorldError> {
        let snapshot = world
            .store()
            .map(|store| store.load_drops(world.seed()))
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            items: snapshot.0.into_iter().map(SavedItem::spawn).collect(),
            scatter: super::scatter::Scatter::new(world.seed()),
            ..Self::default()
        })
    }

    pub(in crate::blocks) fn snapshot(&self, shutdown: bool) -> Option<DropSnapshot> {
        (self.changed || self.elapsed >= MOTION_SAVE_INTERVAL || shutdown && self.elapsed > 0)
            .then(|| DropSnapshot(self.items.iter().map(SavedItem::capture).collect()))
    }

    pub(in crate::blocks) fn submitted(&mut self) {
        self.changed = false;
        self.elapsed = 0;
    }

    pub(in crate::blocks) fn save_failed(&mut self) {
        self.changed = true;
    }
}

#[cfg(test)]
mod tests;
