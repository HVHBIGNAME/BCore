use super::{environment::Exposure, wire, Effects, Experience, Life, Vitals};
use crate::blocks::profile::{invalid, Fields, Tags};
use crate::chunk_store::ChunkStoreVersion;
use bcore_worldgen::structure::template::Nbt;
use std::io;

impl Life {
    pub(in crate::blocks) fn detached(mut self) -> Self {
        self.eating = None;
        self.death = None;
        let env = self.environment;
        self.environment = Exposure::restored(env.air, env.fire, env.frozen);
        self
    }

    pub(in crate::blocks) fn save(
        &self,
        fields: &mut Fields,
        extra: &mut Fields,
        version: ChunkStoreVersion,
    ) {
        let v = &self.vitals;
        fields.extend([
            ("Health".into(), Nbt::Float(v.health)),
            ("foodLevel".into(), Nbt::Int(v.food)),
            ("foodSaturationLevel".into(), Nbt::Float(v.saturation)),
            ("foodExhaustionLevel".into(), Nbt::Float(v.exhaustion)),
            ("foodTickTimer".into(), Nbt::Int(i32::from(v.timer))),
            ("XpP".into(), Nbt::Float(self.xp.progress)),
            ("XpLevel".into(), Nbt::Int(self.xp.level)),
            ("XpTotal".into(), Nbt::Int(self.xp.total)),
            ("active_effects".into(), self.effects.save()),
            ("Air".into(), Nbt::Short(self.environment.air as i16)),
            (
                "Fire".into(),
                Nbt::Short(self.environment.fire.clamp(-20, i16::MAX.into()) as i16),
            ),
        ]);
        if self.environment.frozen != 0 {
            fields.insert(
                "TicksFrozen".into(),
                Nbt::Int(self.environment.frozen.into()),
            );
        }
        let timers = if version == ChunkStoreVersion::V26_3 {
            fields
        } else {
            &mut *extra
        };
        timers.insert("invulnerable_time".into(), Nbt::Int(self.cooldown.into()));
        extra.insert("last_hit".into(), Nbt::Float(self.last_hit));
        extra.insert("age".into(), Nbt::Long(self.age as i64));
        if self.kept_at_death {
            extra.insert("kept_at_death".into(), Nbt::Byte(1));
        }
        if self.environment.fire > i32::from(i16::MAX) {
            extra.insert("fire_ticks".into(), Nbt::Int(self.environment.fire));
        }
    }

    pub(in crate::blocks) fn load(
        fields: &Fields,
        extra: &Fields,
        version: ChunkStoreVersion,
    ) -> io::Result<Self> {
        let health = fields.float("Health")?;
        let food = fields.int("foodLevel")?;
        let saturation = fields.float("foodSaturationLevel")?;
        let exhaustion = fields.float("foodExhaustionLevel")?;
        let timer = fields.int("foodTickTimer")?;
        let xp = Experience {
            level: fields.int("XpLevel")?,
            total: fields.int("XpTotal")?,
            progress: fields.float("XpP")?,
        };
        let air = fields.short("Air")?;
        let fire = if extra.contains_key("fire_ticks") {
            extra.int("fire_ticks")?
        } else {
            fields.short("Fire")?
        };
        let frozen = if fields.contains_key("TicksFrozen") {
            fields.int("TicksFrozen")?
        } else {
            0
        };
        let timers = if version == ChunkStoreVersion::V26_3 {
            fields
        } else {
            extra
        };
        let cooldown = timers.int("invulnerable_time")?;
        let last_hit = extra.float("last_hit")?;
        let age = u64::try_from(extra.long("age")?).map_err(|_| invalid("negative player age"))?;
        let kept_at_death =
            extra.contains_key("kept_at_death") && extra.boolean("kept_at_death")?;
        if !(0.0..=20.).contains(&health)
            || kept_at_death && health > 0.
            || !(0..=20).contains(&food)
            || !(0.0..=21.).contains(&saturation)
            || !(0.0..=40.).contains(&exhaustion)
            || !(0..80).contains(&timer)
            || !(0..=1_000_000).contains(&xp.level)
            || xp.total < 0
            || !(0.0..1.).contains(&xp.progress)
            || !(-19..=300).contains(&air)
            || fire < -20
            || !(0..=140).contains(&frozen)
            || !(0..=20).contains(&cooldown)
            || last_hit < 0.
        {
            return Err(invalid("player state out of range"));
        }
        Ok(Self {
            vitals: Vitals {
                health,
                food,
                saturation,
                exhaustion,
                timer: timer as u8,
                last_sent: (health, food, saturation == 0.),
            },
            xp,
            environment: Exposure::restored(air, fire, frozen as u8),
            effects: Effects::load(fields.required("active_effects")?)?,
            age,
            cooldown: cooldown as u8,
            last_hit,
            kept_at_death,
            ..Default::default()
        })
    }

    pub(in crate::blocks) fn join_frames(&self, out: &mut Vec<u8>, selected: u8, show_death: bool) {
        let v = &self.vitals;
        out.extend(crate::gameplay::encode_update_health(
            v.health,
            v.food,
            v.saturation,
        ));
        out.extend(wire::held(selected));
        out.extend(self.xp.packet());
        self.environment.join_frames(out);
        self.effects.join_frames(out);
        if !self.alive() {
            out.extend(wire::death(if show_death { "You died" } else { "" }));
        }
    }
}
