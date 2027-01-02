//! The `data` compound follows GameRules.codec. Clock state, difficulty and
//! admission fields are stored separately in the BCore extension.
use std::io;

use bcore_worldgen::structure::template::Nbt;

use super::weather::Weather;
use super::{Rule, SettingsSnapshot, Spec, Values};
use crate::chunk_store::ChunkStoreVersion;
use crate::gameplay::{Difficulty, WorldClock};
use crate::nbt::file::{self, identity, invalid, Fields, Tags};

impl Values {
    fn tag(&self) -> Nbt {
        Nbt::Compound(
            Rule::ALL
                .iter()
                .map(|&rule| {
                    let tag = match rule.spec() {
                        Spec::Bool(_) => Nbt::Byte(self.enabled(rule).into()),
                        Spec::Int(..) => Nbt::Int(self.get(rule)),
                    };
                    (rule.key().into(), tag)
                })
                .collect(),
        )
    }

    fn read(data: &Nbt) -> io::Result<Self> {
        let fields = data
            .compound()
            .map_err(|_| invalid("expected game rules compound"))?;
        if fields.len() != Rule::ALL.len() {
            return Err(invalid("unexpected number of game rules"));
        }
        let mut values = Self::default();
        for &rule in Rule::ALL {
            let value = match rule.spec() {
                Spec::Bool(_) => i32::from(fields.boolean(rule.key())?),
                Spec::Int(..) => fields.int(rule.key())?,
            };
            if !rule.spec().accepts(value) {
                return Err(invalid("game rule outside its legal range"));
            }
            values.set(rule, value);
        }
        Ok(values)
    }
}

impl Weather {
    fn tag(&self) -> Nbt {
        Nbt::Compound(Fields::from([
            ("clearWeatherTime".into(), Nbt::Int(self.clear)),
            ("rainTime".into(), Nbt::Int(self.rain)),
            ("thunderTime".into(), Nbt::Int(self.thunder)),
            ("raining".into(), Nbt::Byte(self.raining.into())),
            ("thundering".into(), Nbt::Byte(self.thundering.into())),
            ("rng".into(), Nbt::Long(self.rng.map_or(-1, |s| s as i64))),
        ]))
    }

    fn read(tag: &Nbt) -> io::Result<Self> {
        let fields = tag
            .compound()
            .map_err(|_| invalid("expected weather compound"))?;
        let timer = |name| {
            let value = fields.int(name)?;
            if value < 0 {
                return Err(invalid("negative weather timer"));
            }
            Ok(value)
        };
        let raining = fields.boolean("raining")?;
        let thundering = fields.boolean("thundering")?;
        let rng = match fields.long("rng")? {
            -1 => None,
            n if (0..1_i64 << 48).contains(&n) => Some(n as u64),
            _ => return Err(invalid("invalid weather RNG state")),
        };
        // Java reconstructs strengths from the flags on world load.
        Ok(Self {
            clear: timer("clearWeatherTime")?,
            rain: timer("rainTime")?,
            thunder: timer("thunderTime")?,
            raining,
            thundering,
            rng,
            rain_level: u8::from(raining) as f32,
            thunder_level: u8::from(raining && thundering) as f32,
        })
    }
}

impl SettingsSnapshot {
    fn extension(&self, version: ChunkStoreVersion, seed: i64) -> Fields {
        let mut fields = identity(version, seed);
        fields.extend([
            ("game_time".into(), Nbt::Long(self.clock.game_time)),
            (
                "overworld_time".into(),
                Nbt::Long(self.clock.overworld_time),
            ),
            ("end_time".into(), Nbt::Long(self.clock.end_time)),
            ("difficulty".into(), Nbt::Byte(self.difficulty as i8)),
            ("weather".into(), self.weather.tag()),
        ]);
        fields
    }

    pub(crate) fn encode(&self, version: ChunkStoreVersion, seed: i64) -> io::Result<Vec<u8>> {
        file::encode(&Nbt::Compound(Fields::from([
            ("DataVersion".into(), Nbt::Int(version.data_version())),
            ("bcore".into(), Nbt::Compound(self.extension(version, seed))),
            ("data".into(), self.values.tag()),
        ])))
    }

    pub(crate) fn decode(bytes: &[u8], version: ChunkStoreVersion, seed: i64) -> io::Result<Self> {
        let raw = file::read(bytes)?;
        let root = raw
            .compound()
            .map_err(|_| invalid("expected game rules root"))?;
        if root.len() != 3 || root.int("DataVersion")? != version.data_version() {
            return Err(invalid("unexpected game rules schema or version"));
        }
        let extra = root
            .required("bcore")?
            .compound()
            .map_err(|_| invalid("expected game rules extension"))?;
        let clock = WorldClock {
            game_time: extra.long("game_time")?,
            overworld_time: extra.long("overworld_time")?,
            end_time: extra.long("end_time")?,
        };
        let difficulty = match extra.required("difficulty")? {
            Nbt::Byte(0) => Difficulty::Peaceful,
            Nbt::Byte(1) => Difficulty::Easy,
            Nbt::Byte(2) => Difficulty::Normal,
            Nbt::Byte(3) => Difficulty::Hard,
            _ => return Err(invalid("invalid world difficulty")),
        };
        let snapshot = Self {
            weather: extra
                .get("weather")
                .map(Weather::read)
                .transpose()?
                .unwrap_or_default(),
            clock,
            difficulty,
            values: Values::read(root.required("data")?)?,
            ..Self::default()
        };
        let mut expected = snapshot.extension(version, seed);
        if !extra.contains_key("weather") {
            expected.remove("weather");
        }
        if !(0..=clock.game_time).contains(&clock.end_time) || *extra != expected {
            return Err(invalid("invalid clock or game rules world mismatch"));
        }
        Ok(snapshot)
    }
}
