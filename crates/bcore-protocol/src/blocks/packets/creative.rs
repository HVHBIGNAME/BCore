//! Decode only component values that can survive a profile or chest round trip.
use super::{boolean, bounded, bytes, Cursor, ItemStack, PacketError, ProtocolVersion};
use bcore_worldgen::{loot::LootEngine, WorldgenVersion};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

const INVALID: PacketError = PacketError::Malformed("invalid creative component");
type Input<'a> = Cursor<&'a [u8]>;

fn number(input: &mut Input<'_>) -> Result<u32, PacketError> {
    Ok(bounded(input, i32::MAX, "negative creative value")? as u32)
}

fn key(
    input: &mut Input<'_>,
    version: ProtocolVersion,
    name: &str,
) -> Result<&'static str, PacketError> {
    let registry = match version {
        ProtocolVersion::V26_2 => bcore_registry::vanilla(),
        ProtocolVersion::V26_3 => bcore_registry::vanilla_26_3(),
    };
    registry.registries[name]
        .get(number(input)? as usize)
        .map(|entry| entry.key.as_str())
        .ok_or(INVALID)
}

fn value(
    input: &mut Input<'_>,
    version: ProtocolVersion,
    engine: &LootEngine,
    component: &str,
) -> Result<Value, PacketError> {
    match component {
        "minecraft:damage" | "minecraft:ominous_bottle_amplifier" => Ok(number(input)?.into()),
        "minecraft:instrument" => {
            let id = number(input)?.checked_sub(1).ok_or(INVALID)?;
            Ok(engine.instrument_key(id).ok_or(INVALID)?.into())
        }
        "minecraft:enchantments" | "minecraft:stored_enchantments" => {
            let mut entries = Map::new();
            for _ in 0..bounded(input, 43, "too many enchantments")? {
                let id = engine.enchantment_key(number(input)?).ok_or(INVALID)?;
                if entries.insert(id.into(), number(input)?.into()).is_some() {
                    return Err(INVALID);
                }
            }
            Ok(Value::Object(entries))
        }
        "minecraft:potion_contents" => {
            let potion = if boolean(input)? {
                json!({"potion": key(input, version, "POTION")?})
            } else {
                json!({})
            };
            if bytes::<3>(input)? != [0; 3] {
                return Err(INVALID);
            }
            Ok(potion)
        }
        "minecraft:suspicious_stew_effects" => {
            let mut effects = Vec::new();
            for _ in 0..bounded(input, 32, "too many creative stew effects")? {
                let id = key(input, version, "MOB_EFFECT")?;
                effects.push(json!({"id": id, "duration": number(input)?}));
            }
            Ok(Value::Array(effects))
        }
        _ => Err(INVALID),
    }
}

pub(super) fn decode(
    input: &mut Input<'_>,
    version: ProtocolVersion,
    native: u32,
    count: u8,
) -> Result<ItemStack, PacketError> {
    let engine = LootEngine::vanilla_for(match version {
        ProtocolVersion::V26_2 => WorldgenVersion::V26_2,
        ProtocolVersion::V26_3 => WorldgenVersion::V26_3,
    })
    .map_err(|_| INVALID)?;
    let mut stack = engine
        .item_stack_by_id(native, count.into())
        .map_err(|_| INVALID)?;
    let added = bounded(input, 7, "too many creative components")?;
    if stack.is_empty() || number(input)? != 0 {
        return Err(INVALID);
    }
    let mut seen = BTreeSet::new();
    for _ in 0..added {
        let component = key(input, version, "DATA_COMPONENT_TYPE")?;
        if !seen.insert(component) {
            return Err(INVALID);
        }
        let size = bounded(input, 4096, "oversized creative component")? as usize;
        let start = input.position() as usize;
        let mut payload = Cursor::new(input.get_ref().get(start..start + size).ok_or(INVALID)?);
        let decoded = value(&mut payload, version, engine, component)?;
        if payload.position() != size as u64 {
            return Err(INVALID);
        }
        engine
            .set_component(&mut stack, component, decoded)
            .map_err(|_| INVALID)?;
        input.set_position((start + size) as u64);
    }
    Ok(stack)
}
