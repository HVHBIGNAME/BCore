//! Gameplay and Level inventories share the same typed stack. Only the
//! persistent patch travels over the wire; the client supplies item defaults.
use bcore_core::varint::encode_varint;
use bcore_worldgen::loot::{ItemStack, LootEngine};
use bcore_worldgen::structure::template::Nbt;
use serde_json::Value;
use std::io;

use super::profile::invalid;
use crate::chunk_store::ChunkStoreVersion;

pub(super) type Slot = Option<ItemStack>;

pub(super) fn stack_tag(version: ChunkStoreVersion, item: &ItemStack) -> io::Result<Nbt> {
    if !admitted(item) || !LootEngine::vanilla_for(version.worldgen()).is_ok_and(|e| e.owns(item)) {
        return Err(invalid("invalid stack or foreign item catalog"));
    }
    item.to_nbt()
        .map_err(|_| invalid("unsupported persistent item"))
}

pub(super) fn read_stack(version: ChunkStoreVersion, tag: &Nbt) -> io::Result<ItemStack> {
    let item = LootEngine::vanilla_for(version.worldgen())
        .and_then(|engine| engine.item_stack_from_json(&tag.to_json()))
        .map_err(|_| invalid("invalid persistent item"))?
        .filter(admitted)
        .ok_or_else(|| invalid("empty or oversized item stack"))?;
    if stack_tag(version, &item)? != *tag {
        return Err(invalid("item differs from its persistent NBT"));
    }
    Ok(item)
}

pub(super) fn plain_for(version: ChunkStoreVersion, item: u32, count: u8) -> Option<ItemStack> {
    let native = match version {
        ChunkStoreVersion::V26_2 => item,
        ChunkStoreVersion::V26_3 => bcore_registry::remap_gameplay_item_to_26_3(item)?,
    };
    let stack = LootEngine::vanilla_for(version.worldgen())
        .ok()?
        .item_stack_by_id(native, count.into())
        .ok()?;
    admitted(&stack).then_some(stack)
}

#[cfg(test)]
pub(super) fn plain(item: u32, count: u8) -> Option<ItemStack> {
    plain_for(ChunkStoreVersion::V26_2, item, count)
}

pub(super) fn admitted(stack: &ItemStack) -> bool {
    !stack.is_empty()
        && stack.count() <= stack.max_stack_size()
        && stack
            .persistent_patch()
            .get("minecraft:suspicious_stew_effects")
            .is_none_or(|value| {
                value.as_array().is_some_and(|entries| {
                    entries.len() <= 1024
                        && entries
                            .iter()
                            .all(|entry| entry.get("duration").is_none_or(|n| n.as_u64().is_some()))
                })
            })
}

pub(super) fn write(out: &mut Vec<u8>, stack: Option<&ItemStack>) {
    let Some(stack) = stack else {
        out.push(0);
        return;
    };
    debug_assert!(admitted(stack));
    encode_varint(stack.count(), out);
    encode_varint(stack.gameplay_id() as i32, out);
    let patch = stack.persistent_patch();
    encode_varint(patch.len() as i32, out);
    out.push(0); // The persistent chest codec has no removal entries.
    for (key, value) in patch {
        // Shared frames use the 776 patch vocabulary. Stream26_3 translates
        // these component IDs once, independently of the stack's native defaults.
        let engine = LootEngine::vanilla().expect("initialized shared patch codec");
        let component = engine
            .component_numeric_id(key)
            .expect("persistent component");
        encode_varint(component as i32, out);
        component_value(engine, key, value, out);
    }
}

fn component_value(engine: &LootEngine, key: &str, value: &Value, out: &mut Vec<u8>) {
    match key {
        "minecraft:damage" | "minecraft:ominous_bottle_amplifier" => {
            encode_varint(value.as_i64().expect("persistent integer") as i32, out);
        }
        "minecraft:enchantments" | "minecraft:stored_enchantments" => {
            let values = value.as_object().expect("persistent enchantments");
            encode_varint(values.len() as i32, out);
            for (id, level) in values {
                let enchantment = engine
                    .enchantment_numeric_id(id)
                    .expect("registered enchantment");
                encode_varint(enchantment as i32, out);
                encode_varint(level.as_i64().expect("enchantment level") as i32, out);
            }
        }
        "minecraft:instrument" => {
            let id = value.as_str().expect("instrument key");
            // A zero holder denotes an inline instrument definition.
            encode_varint(
                engine
                    .instrument_numeric_id(id)
                    .expect("registered instrument") as i32
                    + 1,
                out,
            );
        }
        "minecraft:potion_contents" => {
            if let Some(id) = value["potion"].as_str() {
                out.push(1);
                encode_varint(
                    engine.potion_numeric_id(id).expect("registered potion") as i32,
                    out,
                );
            } else {
                out.push(0);
            }
            out.extend([0, 0, 0]); // colour, custom effects, custom name
        }
        "minecraft:suspicious_stew_effects" => {
            let effects = value.as_array().expect("persistent stew effects");
            encode_varint(effects.len() as i32, out);
            for effect in effects {
                let name = effect["id"].as_str().expect("effect key");
                let id = bcore_registry::registry_id("MOB_EFFECT", name)
                    .expect("registered stew effect");
                encode_varint(id as i32, out);
                encode_varint(effect["duration"].as_i64().unwrap_or(160) as i32, out);
            }
        }
        _ => unreachable!("component outside the persistent chest codec: {key}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::packets;
    use crate::packet::read_frame;
    use crate::protocol_26_3::translate_outbound_play_packet_26_2_to_26_3;
    use std::io::Cursor;

    #[test]
    fn persistent_patches_match_both_native_inventory_encoders() {
        let data: Value = serde_json::from_str(include_str!(
            "../../../bcore-worldgen/tests/data/chest_loot_26_3.json"
        ))
        .unwrap();
        let samples = data["samples"].as_object().unwrap();
        assert_eq!(samples.len(), 7);
        for version in [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3] {
            let engine = LootEngine::vanilla_for(version.worldgen()).unwrap();
            for (key, input) in samples {
                let stack = engine.item_stack_from_json(input).unwrap().unwrap();
                let packet = packets::inventory_slot(8, Some(&stack));
                let (id, bytes) = read_frame(&mut Cursor::new(packet)).unwrap();
                let (id, body) = match version {
                    ChunkStoreVersion::V26_2 => (id, bytes),
                    ChunkStoreVersion::V26_3 => {
                        translate_outbound_play_packet_26_2_to_26_3(id, &bytes).unwrap()
                    }
                };
                let expected = &data[version.minecraft()]["packets"][key];
                assert_eq!(id, expected[1].as_i64().unwrap() as i32);
                let hex: String = body.iter().map(|byte| format!("{byte:02x}")).collect();
                assert_eq!(expected[2], hex, "{version:?} {key}");
            }
        }
        for name in ["MOB_EFFECT", "POTION"] {
            let old = &bcore_registry::vanilla().registries[name];
            let new = &bcore_registry::vanilla_26_3().registries[name];
            assert_eq!(old.len(), new.len());
            assert!(old
                .iter()
                .zip(new)
                .all(|(a, b)| a.id == b.id && a.key == b.key));
        }
    }
}
