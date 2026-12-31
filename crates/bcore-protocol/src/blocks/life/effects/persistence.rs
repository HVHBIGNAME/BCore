use super::{Effects, Instance, Status};
use crate::blocks::profile::{compound_list, invalid, Fields, Tags};
use bcore_worldgen::structure::template::Nbt;
use std::io;

impl Effects {
    pub(in crate::blocks::life) fn save(&self) -> Nbt {
        let mut values = Vec::with_capacity(self.0.len());
        for (&status, stack) in &self.0 {
            let mut hidden = None;
            for (i, instance) in stack.iter().enumerate().rev() {
                let mut fields = Fields::from([
                    ("duration".into(), Nbt::Int(instance.ticks)),
                    ("show_icon".into(), Nbt::Byte(instance.visible.into())),
                ]);
                if !instance.visible {
                    fields.insert("show_particles".into(), Nbt::Byte(0));
                }
                if instance.amplifier != 0 {
                    fields.insert("amplifier".into(), Nbt::Byte(instance.amplifier as i8));
                }
                if let Some(details) = hidden.take() {
                    fields.insert("hidden_effect".into(), details);
                }
                if i == 0 {
                    let key = bcore_registry::registry_key("MOB_EFFECT", status as u32)
                        .expect("registered player effect");
                    fields.insert("id".into(), Nbt::String(key.into()));
                    values.push(Nbt::Compound(fields));
                } else {
                    hidden = Some(Nbt::Compound(fields));
                }
            }
        }
        Nbt::List {
            element_type: if values.is_empty() { 0 } else { 10 },
            values,
        }
    }

    pub(in crate::blocks::life) fn load(tag: &Nbt) -> io::Result<Self> {
        let mut effects = Self::default();
        for tag in compound_list(tag)? {
            let status = tag
                .get("id")
                .and_then(Nbt::string)
                .and_then(Status::parse)
                .ok_or_else(|| invalid("unsupported player effect"))?;
            let mut stack: Vec<Instance> = Vec::new();
            let mut next = Some(tag);
            while let Some(tag) = next {
                let row = tag
                    .compound()
                    .map_err(|_| invalid("invalid effect details"))?;
                let amplifier = match row.get("amplifier") {
                    None => 0,
                    Some(Nbt::Byte(b)) => *b as u8,
                    _ => return Err(invalid("invalid effect amplifier")),
                };
                let ticks = row.int("duration")?;
                let visible = row.boolean("show_icon")?;
                let instance = Instance {
                    amplifier,
                    ticks,
                    visible,
                };
                if !matches!(ticks, -1 | 1..=20_000_000)
                    || stack.last().is_some_and(|prior| {
                        prior.amplifier <= amplifier || !instance.longer_than(*prior)
                    })
                {
                    return Err(invalid("invalid player effect duration or order"));
                }
                stack.push(instance);
                next = row.get("hidden_effect");
            }
            if effects.0.insert(status, stack).is_some() {
                return Err(invalid("duplicate player effect"));
            }
        }
        Ok(effects)
    }

    pub(in crate::blocks::life) fn join_frames(&self, out: &mut Vec<u8>) {
        for (&status, stack) in &self.0 {
            out.extend(stack[0].packet(status, true));
        }
    }
}
