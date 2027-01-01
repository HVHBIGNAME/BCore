//! Typed player fields shared by the two vanilla codecs. The extension holds
//! BCore's admission data and state without an equivalent vanilla field.
use std::collections::BTreeMap;
use std::io;

use bcore_worldgen::structure::template::Nbt;

use super::{Inventory, Key, Life, PlayerContext, Snapshot};
use crate::blocks::stack::{read_stack, stack_tag};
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
                format!("missing NBT field {name}"),
            )
        })
    }

    fn int(&self, name: &str) -> io::Result<i32> {
        match self.required(name)? {
            Nbt::Int(v) => Ok(*v),
            _ => Err(invalid("expected Int field")),
        }
    }

    fn short(&self, name: &str) -> io::Result<i32> {
        match self.required(name)? {
            Nbt::Short(v) => Ok(i32::from(*v)),
            _ => Err(invalid("expected Short field")),
        }
    }

    fn long(&self, name: &str) -> io::Result<i64> {
        match self.required(name)? {
            Nbt::Long(v) => Ok(*v),
            _ => Err(invalid("expected Long field")),
        }
    }

    fn float(&self, name: &str) -> io::Result<f32> {
        match self.required(name)? {
            Nbt::Float(v) if v.is_finite() => Ok(*v),
            _ => Err(invalid("expected finite Float field")),
        }
    }

    fn boolean(&self, name: &str) -> io::Result<bool> {
        match self.required(name)? {
            Nbt::Byte(v @ 0..=1) => Ok(*v == 1),
            _ => Err(invalid("expected boolean Byte field")),
        }
    }

    fn double(&self, name: &str) -> io::Result<f64> {
        match self.required(name)? {
            Nbt::Double(v) if v.is_finite() => Ok(*v),
            _ => Err(invalid("expected finite Double field")),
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

pub(in crate::blocks) fn doubles(v: [f64; 3]) -> Nbt {
    Nbt::List {
        element_type: 6,
        values: v.into_iter().map(Nbt::Double).collect(),
    }
}

pub(in crate::blocks) fn vector(tag: &Nbt) -> io::Result<[f64; 3]> {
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

impl Inventory {
    fn save(
        &self,
        fields: &mut Fields,
        extra: &mut Fields,
        version: ChunkStoreVersion,
    ) -> io::Result<()> {
        let mut values = Vec::new();
        for slot in 0..36 {
            if let Some(stack) = self.get(slot) {
                let mut item = stack_tag(version, stack)?;
                item.compound_mut()
                    .expect("item compound")
                    .insert("Slot".into(), Nbt::Byte(slot as i8));
                values.push(item);
            }
        }
        let mut equipment = Fields::new();
        if let Some(item) = self.get(40) {
            equipment.insert("offhand".into(), stack_tag(version, item)?);
        }
        if let Some(item) = self.cursor() {
            extra.insert("cursor".into(), stack_tag(version, item)?);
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

    fn load(fields: &Fields, extra: &Fields, version: ChunkStoreVersion) -> io::Result<Self> {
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
            inv.set(slot, Some(read_stack(version, &Nbt::Compound(item))?));
        }
        let equipment = fields
            .required("equipment")?
            .compound()
            .map_err(|_| invalid("expected equipment compound"))?;
        let read = |tag: &Nbt| read_stack(version, tag);
        inv.set(40, equipment.get("offhand").map(read).transpose()?);
        inv.restore_cursor(extra.get("cursor").map(read).transpose()?);
        inv.take_dirty();
        Ok(inv)
    }
}

pub(in crate::blocks) fn uuid_tag(bytes: [u8; 16]) -> Nbt {
    Nbt::IntArray(
        bytes
            .chunks_exact(4)
            .map(|word| i32::from_be_bytes(word.try_into().unwrap()))
            .collect(),
    )
}

pub(in crate::blocks) fn identity(version: ChunkStoreVersion, seed: i64) -> Fields {
    Fields::from([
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
    ])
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
            ("UUID".into(), uuid_tag(key.0)),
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
        let mut extra = identity(version, seed);
        extra.insert("rise".into(), Nbt::Double(ctx.motion.rise));
        if let Some(rng) = &ctx.drop_random {
            extra.insert("drop_random".into(), Nbt::Long(rng.state() as i64));
        }
        ctx.life.save(&mut fields, &mut extra, version);
        self.inventory.save(&mut fields, &mut extra, version)?;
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
            || *fields.required("UUID")? != uuid_tag(key.0)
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
        if extra.contains_key("drop_random") {
            let state = extra.long("drop_random")?;
            context.drop_random = Some(
                bcore_worldgen::loot::LegacyRandom::from_state(state as u64)
                    .ok_or_else(|| invalid("invalid player drop RNG state"))?,
            );
        }
        if !crate::world::valid_position(context.position)
            || !(-3.92..=0.42).contains(&context.motion.velocity_y)
            || !(0.0..=40_000_001.).contains(&context.motion.fall)
            || !(0.0..=1.26).contains(&context.motion.rise)
        {
            return Err(invalid("invalid player location or motion"));
        }
        let snapshot = Self {
            context,
            inventory: Inventory::load(fields, extra, version)?,
        };
        // Reject any unsupported field, component, type or ability combination
        // instead of silently stripping data the next time this player saves.
        if snapshot.encode(version, seed, key)? != *tag {
            return Err(invalid("unsupported or noncanonical player data"));
        }
        Ok(snapshot)
    }
}
