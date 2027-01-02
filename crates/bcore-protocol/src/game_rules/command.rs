use super::{Rule, Spec, Values};
use crate::chunk_store::ChunkStoreVersion;
use crate::nbt::{write_nbt_string, TAG_COMPOUND, TAG_END, TAG_LIST, TAG_STRING};

/// A validated query or assignment. Resolve the previous value on the tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleCommand {
    pub(super) rule: Rule,
    value: Option<i32>,
}

impl RuleCommand {
    pub(crate) fn parse(args: &str) -> Result<Self, &'static str> {
        let (key, raw) = match args.split_once(' ') {
            Some((key, raw)) => (key, Some(raw)),
            None => (args, None),
        };
        let rule = Rule::parse(key)
            .ok_or("Неизвестное правило. Используйте /gamerule <правило> [значение]")?;
        let value = raw.map(|v| parse_value(rule.spec(), v)).transpose()?;
        Ok(Self { rule, value })
    }

    pub(super) fn apply(self, version: ChunkStoreVersion, values: &mut Values) -> Reply {
        let rule = self.rule;
        let old = values.get(rule);
        let value = self.value.unwrap_or(old);
        let key = match self.value {
            None => "commands.gamerule.query",
            Some(v) if v == old && version == ChunkStoreVersion::V26_3 => {
                "commands.gamerule.not_set"
            }
            Some(v) => {
                values.set(rule, v);
                "commands.gamerule.set"
            }
        };
        Reply {
            key,
            rule,
            value,
            changed: old != value,
        }
    }
}

fn parse_value(spec: Spec, raw: &str) -> Result<i32, &'static str> {
    match spec {
        Spec::Bool(_) => match raw {
            "true" | "\"true\"" | "'true'" => Ok(1),
            "false" | "\"false\"" | "'false'" => Ok(0),
            _ => Err("Укажите true или false"),
        },
        Spec::Int(..) => raw
            .parse::<i32>()
            .ok()
            .filter(|&n| !raw.starts_with('+') && spec.accepts(n))
            .ok_or("Укажите целое число в допустимом диапазоне"),
    }
}

pub(super) struct Reply {
    pub(super) key: &'static str,
    rule: Rule,
    pub(super) value: i32,
    pub(super) changed: bool,
}

impl Reply {
    fn text(&self) -> String {
        match self.rule.spec() {
            Spec::Bool(_) => (self.value == 1).to_string(),
            Spec::Int(..) => self.value.to_string(),
        }
    }

    pub(super) fn console(&self) -> String {
        let label = match self.key {
            "commands.gamerule.set" => "Установлено",
            "commands.gamerule.not_set" => "Значение уже установлено",
            _ => "Правило",
        };
        format!("{label}: {} = {}", self.rule.name(), self.text())
    }

    /// Client language files supply the templates for query, set and not_set.
    pub(super) fn packet(&self) -> Vec<u8> {
        let mut body = vec![TAG_COMPOUND, TAG_LIST];
        write_nbt_string("with", &mut body);
        body.push(TAG_STRING);
        body.extend(2_i32.to_be_bytes());
        write_nbt_string(self.rule.name(), &mut body);
        write_nbt_string(&self.text(), &mut body);
        translated(body, self.key)
    }
}

pub(super) fn weather_packet(key: &str) -> Vec<u8> {
    translated(vec![TAG_COMPOUND], key)
}

pub(super) fn weather_notice(name: &str, key: &str) -> Vec<u8> {
    let mut body = vec![TAG_COMPOUND, TAG_LIST];
    write_nbt_string("with", &mut body);
    body.push(TAG_COMPOUND);
    body.extend(2_i32.to_be_bytes());
    for (field, value) in [("text", name), ("translate", key)] {
        body.push(TAG_STRING);
        write_nbt_string(field, &mut body);
        write_nbt_string(value, &mut body);
        body.push(TAG_END);
    }
    translated(body, "chat.type.admin")
}

fn translated(mut body: Vec<u8>, key: &str) -> Vec<u8> {
    body.push(TAG_STRING);
    write_nbt_string("translate", &mut body);
    write_nbt_string(key, &mut body);
    body.extend([TAG_END, 0]);
    let mut packet = Vec::new();
    crate::packet::write_packet(&mut packet, crate::chat::CB_SYSTEM_CHAT, &body);
    packet
}
