//! Typed player fields shared by the two vanilla codecs. The extension holds
//! BCore's admission data and state without an equivalent vanilla field.
use std::collections::BTreeMap;
use std::io;

use bcore_worldgen::loot::{ItemStack, LootEngine};
use bcore_worldgen::structure::template::Nbt;

use super::{Inventory, Key, Life, PlayerContext, Snapshot};
use crate::blocks::stack;
use crate::chunk_store::ChunkStoreVersion;
use crate::gameplay::{GameMode, DEFAULT_FLYING_SPEED, DEFAULT_WALKING_SPEED};

pub(in crate::blocks) type Fields = BTreeMap<String, Nbt>;

pub(in crate::blocks) fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

pub(in crate::blocks) trait Tags {
    fn required(&self, name: &str) -> io::Result<&Nbt>;
    fn int(&self, name: &str) -> io::Result<i32>;
    fn short(&self, name: &str) -> io::Result<i32>;
    fn long(&self, name: &str) -> io::Result<i64>;
    fn float(&self, name: &str) -> io::Result<f32>;
    fn boolean(&self, name: &str) -> io::Result<bool>;
    fn double(&self, name: &str) -> io::Result<f64>;
}

impl Tags for Fields {
    fn required(&self, name: &str) -> io::Result<&Nbt> {
        self.get(name).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("missing player field {name}"),
            )
        })
    }

    fn int(&self, name: &str) -> io::Result<i32> {
        match self.required(name)? {
            Nbt::Int(v) => Ok(*v),
            _ => Err(invalid("expected Int player field")),
        }
    }

    fn short(&self, name: &str) -> io::Result<i32> {
        match self.required(name)? {
            Nbt::Short(v) => Ok(i32::from(*v)),
            _ => Err(invalid("expected Short player field")),
        }
    }

    fn long(&self, name: &str) -> io::Result<i64> {
        match self.required(name)? {
            Nbt::Long(v) => Ok(*v),
            _ => Err(invalid("expected Long player field")),
        }
    }

    fn float(&self, name: &str) -> io::Result<f32> {
        match self.required(name)? {
            Nbt::Float(v) if v.is_finite() => Ok(*v),
            _ => Err(invalid("expected finite Float player field")),
        }
    }

    fn boolean(&self, name: &str) -> io::Result<bool> {
        match self.required(name)? {
            Nbt::Byte(v @ 0..=1) => Ok(*v == 1),
            _ => Err(invalid("expected boolean Byte player field")),
        }
    }

    fn double(&self, name: &str) -> io::Result<f64> {
        match self.required(name)? {
            Nbt::Double(v) if v.is_finite() => Ok(*v),
            _ => Err(invalid("expected finite Double player field")),
        }
    }
}

pub(in crate::blocks) fn compound_list(tag: &Nbt) -> io::Result<&[Nbt]> {
    match tag {
        Nbt::List {
            element_type: 10,
            values,
        } => Ok(values),
        Nbt::List {
            element_type: 0,
            values,
        } if values.is_empty() => Ok(values),
        _ => Err(invalid("expected Compound list or empty End list")),
    }
}

fn doubles(v: [f64; 3]) -> Nbt {
    Nbt::List {
        element_type: 6,
        values: v.into_iter().map(Nbt::Double).collect(),
    }
}

fn vector(tag: &Nbt) -> io::Result<[f64; 3]> {
    if let Nbt::List {
        element_type: 6,
        values,
    } = tag
    {
        if let [Nbt::Double(x), Nbt::Double(y), Nbt::Double(z)] = values.as_slice() {
            return Ok([*x, *y, *z]);
        }
    }
    Err(invalid("expected three Doubles"))
}

fn rotation(tag: &Nbt) -> io::Result<[f32; 2]> {
    if let Nbt::List {
        element_type: 5,
        values,
    } = tag
    {
        if let [Nbt::Float(yaw), Nbt::Float(pitch)] = values.as_slice() {
            if yaw.abs() < 360. && pitch.abs() <= 90. {
                return Ok([*yaw, *pitch]);
            }
        }
    }
    Err(invalid("invalid player rotation"))
}

fn abilities(mode: GameMode) -> Nbt {
    let flag = |mask: u8| Nbt::Byte((mode.ability_flags() & mask != 0).into());
    Nbt::Compound(Fields::from([
        ("invulnerable".into(), flag(1)),
        ("flying".into(), flag(2)),
        ("mayfly".into(), flag(4)),
        ("instabuild".into(), flag(8)),
        (
            "mayBuild".into(),
            Nbt::Byte(matches!(mode, GameMode::Survival | GameMode::Creative).into()),
        ),
        ("walkSpeed".into(), Nbt::Float(DEFAULT_WALKING_SPEED)),
        ("flySpeed".into(), Nbt::Float(DEFAULT_FLYING_SPEED)),
    ]))
}

fn stack_tag(item: &ItemStack) -> io::Result<Nbt> {
    item.to_nbt()
        .map_err(|_| invalid("unsupported player item"))
}

fn read_stack(tag: &Nbt) -> io::Result<ItemStack> {
    let item = LootEngine::vanilla()
        .and_then(|engine| engine.item_stack_from_json(&tag.to_json()))
        .map_err(|_| invalid("invalid player item"))?
        .filter(stack::admitted)
        .ok_or_else(|| invalid("empty or oversized player stack"))?;
    if stack_tag(&item)? != *tag {
        return Err(invalid("player item differs from its persistent NBT"));
    }
    Ok(item)
}

impl Inventory {
    fn save(&self, fields: &mut Fields, extra: &mut Fields) -> io::Result<()> {
        let mut values = Vec::new();
        for slot in 0..36 {
            if let Some(stack) = self.get(slot) {
                let mut item = stack_tag(stack)?;
                item.compound_mut()
                    .expect("item compound")
                    .insert("Slot".into(), Nbt::Byte(slot as i8));
                values.push(item);
            }
        }
        let mut equipment = Fields::new();
        if let Some(item) = self.get(40) {
            equipment.insert("offhand".into(), stack_tag(item)?);
        }
        if let Some(item) = self.cursor() {
            extra.insert("cursor".into(), stack_tag(item)?);
        }
        fields.insert("equipment".into(), Nbt::Compound(equipment));
        fields.insert("SelectedItemSlot".into(), Nbt::Int(self.selected.into()));
        fields.insert(
            "Inventory".into(),
            Nbt::List {
                element_type: if values.is_empty() { 0 } else { 10 },
                values,
            },
        );
        Ok(())
    }

    fn load(fields: &Fields, extra: &Fields) -> io::Result<Self> {
        let mut inv = Self::default();
        let selected = fields.int("SelectedItemSlot")?;
        let rows = compound_list(fields.required("Inventory")?)?;
        if !(0..9).contains(&selected) || rows.len() > 36 {
            return Err(invalid("invalid player inventory size or selection"));
        }
        inv.selected = selected as u8;
        for row in rows {
            let mut item = row
                .compound()
                .map_err(|_| invalid("expected item compound"))?
                .clone();
            let slot = match item.remove("Slot") {
                Some(Nbt::Byte(slot @ 0..=35)) => slot as u8,
                _ => return Err(invalid("invalid inventory Slot")),
            };
            if inv.get(slot).is_some() {
                return Err(invalid("duplicate inventory Slot"));
            }
            inv.set(slot, Some(read_stack(&Nbt::Compound(item))?));
        }
        let equipment = fields
            .required("equipment")?
            .compound()
            .map_err(|_| invalid("expected equipment compound"))?;
        inv.set(40, equipment.get("offhand").map(read_stack).transpose()?);
        inv.restore_cursor(extra.get("cursor").map(read_stack).transpose()?);
        inv.take_dirty();
        Ok(inv)
    }
}

impl Key {
    fn tag(self) -> Nbt {
        Nbt::IntArray(
            self.0
                .chunks_exact(4)
                .map(|word| i32::from_be_bytes(word.try_into().unwrap()))
                .collect(),
        )
    }
}

impl Snapshot {
    pub(super) fn encode(
        &self,
        version: ChunkStoreVersion,
        seed: i64,
        key: Key,
    ) -> io::Result<Nbt> {
        let ctx = &self.context;
        let mut fields = Fields::from([
            ("DataVersion".into(), Nbt::Int(version.data_version())),
            ("UUID".into(), key.tag()),
            (
                "Dimension".into(),
                Nbt::String("minecraft:overworld".into()),
            ),
            ("Pos".into(), doubles(ctx.position)),
            ("Motion".into(), doubles([0., ctx.motion.velocity_y, 0.])),
            (
                "Rotation".into(),
                Nbt::List {
                    element_type: 5,
                    values: ctx.rotation.into_iter().map(Nbt::Float).collect(),
                },
            ),
            ("OnGround".into(), Nbt::Byte(ctx.grounded.into())),
            ("fall_distance".into(), Nbt::Double(ctx.motion.fall)),
            ("playerGameType".into(), Nbt::Int(ctx.game_mode.id())),
            ("abilities".into(), abilities(ctx.game_mode)),
        ]);
        let mut extra = Fields::from([
            ("schema".into(), Nbt::Int(1)),
            ("seed".into(), Nbt::Long(seed)),
            (
                "registry".into(),
                Nbt::ByteArray(
                    version
                        .registry_fingerprint()
                        .into_iter()
                        .map(|b| b as i8)
                        .collect(),
                ),
            ),
            ("rise".into(), Nbt::Double(ctx.motion.rise)),
        ]);
        ctx.life.save(&mut fields, &mut extra, version);
        self.inventory.save(&mut fields, &mut extra)?;
        fields.insert("bcore".into(), Nbt::Compound(extra));
        Ok(Nbt::Compound(fields))
    }

    pub(super) fn decode(
        tag: &Nbt,
        version: ChunkStoreVersion,
        seed: i64,
        key: Key,
    ) -> io::Result<Self> {
        let fields = tag
            .compound()
            .map_err(|_| invalid("expected player compound"))?;
        let extra = fields
            .required("bcore")?
            .compound()
            .map_err(|_| invalid("invalid BCore profile"))?;
        if fields.int("DataVersion")? != version.data_version()
            || *fields.required("UUID")? != key.tag()
            || extra.int("schema")? != 1
            || extra.long("seed")? != seed
        {
            return Err(invalid("player identity or world mismatch"));
        }
        let mut context = PlayerContext {
            position: vector(fields.required("Pos")?)?,
            grounded: fields.boolean("OnGround")?,
            rotation: rotation(fields.required("Rotation")?)?,
            game_mode: GameMode::from_id(fields.int("playerGameType")?)
                .ok_or_else(|| invalid("invalid game mode"))?,
            life: Life::load(fields, extra, version)?,
            ..PlayerContext::default()
        };
        context.motion.velocity_y = vector(fields.required("Motion")?)?[1];
        context.motion.fall = fields.double("fall_distance")?;
        context.motion.rise = extra.double("rise")?;
        if !crate::world::valid_position(context.position)
            || !(-3.92..=0.42).contains(&context.motion.velocity_y)
            || !(0.0..=40_000_001.).contains(&context.motion.fall)
            || !(0.0..=1.26).contains(&context.motion.rise)
        {
            return Err(invalid("invalid player location or motion"));
        }
        let snapshot = Self {
            context,
            inventory: Inventory::load(fields, extra)?,
        };
        // Reject any unsupported field, component, type or ability combination
        // instead of silently stripping data the next time this player saves.
        if snapshot.encode(version, seed, key)? != *tag {
            return Err(invalid("unsupported or noncanonical player data"));
        }
        Ok(snapshot)
    }
}
