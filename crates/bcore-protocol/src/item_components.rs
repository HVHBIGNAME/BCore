//! 26.2 <-> 26.3 item-stack, data-component patch and entity-metadata translation.
//!
//! Item component types were renumbered in 26.3 (111 -> 122 types, 69 existing
//! types moved) and several component payloads embed versioned item, block or
//! entity-type registry IDs. Entity metadata keeps the same serializer IDs for
//! the pre-26.3 serializers, but individual values (notably `ITEM_STACK` and
//! `BLOCK_STATE`) also carry versioned ids.
//!
//! This module parses the actual stream layout of each supported component so
//! payload boundaries are exact. Unsupported component payloads fail closed
//! (`None` => the caller drops the frame) rather than emitting a malformed
//! component patch.

use bcore_core::varint::encode_varint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodecDirection {
    To26_3,
    To26_2,
}

impl CodecDirection {
    fn registry_id(self, registry: &str, id: u32) -> Option<u32> {
        match self {
            Self::To26_3 => bcore_registry::remap_registry_id_26_2_to_26_3(registry, id),
            Self::To26_2 => bcore_registry::remap_registry_id_26_3_to_26_2(registry, id),
        }
    }

    fn block_state_id(self, id: u32) -> Option<u32> {
        match self {
            Self::To26_3 => bcore_registry::remap_block_state_26_2_to_26_3(id),
            Self::To26_2 => bcore_registry::remap_block_state_26_3_to_26_2(id),
        }
    }

    fn component_key(self, id: u32) -> Option<&'static str> {
        match self {
            Self::To26_3 => bcore_registry::registry_key("DATA_COMPONENT_TYPE", id),
            Self::To26_2 => bcore_registry::vanilla_26_3()
                .registries
                .get("DATA_COMPONENT_TYPE")?
                .get(id as usize)
                .map(|entry| entry.key.as_str()),
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], at: usize) -> Self {
        Self { data, at }
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.at
    }

    fn u8(&mut self) -> Option<u8> {
        let value = *self.data.get(self.at)?;
        self.at += 1;
        Some(value)
    }

    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(len)?;
        let value = self.data.get(self.at..end)?;
        self.at = end;
        Some(value)
    }

    fn varint(&mut self) -> Option<i32> {
        let mut value = 0u32;
        for index in 0..5 {
            let byte = self.u8()?;
            value |= u32::from(byte & 0x7f) << (index * 7);
            if byte & 0x80 == 0 {
                return i32::try_from(value).ok();
            }
        }
        None
    }

    fn copy_varint(&mut self, out: &mut Vec<u8>) -> Option<i32> {
        let start = self.at;
        let value = self.varint()?;
        out.extend_from_slice(&self.data[start..self.at]);
        Some(value)
    }

    fn copy_varlong(&mut self, out: &mut Vec<u8>) -> Option<()> {
        let start = self.at;
        for _ in 0..10 {
            let byte = self.u8()?;
            if byte & 0x80 == 0 {
                out.extend_from_slice(&self.data[start..self.at]);
                return Some(());
            }
        }
        None
    }
}

fn write_varint(value: i32, out: &mut Vec<u8>) {
    encode_varint(value, out);
}

fn copy_bytes(reader: &mut Reader<'_>, out: &mut Vec<u8>, len: usize) -> Option<()> {
    out.extend_from_slice(reader.bytes(len)?);
    Some(())
}

fn copy_string(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    let len = reader.varint()?;
    if len < 0 || len as usize > reader.remaining() {
        return None;
    }
    let bytes = reader.bytes(len as usize)?;
    write_varint(len, out);
    out.extend_from_slice(bytes);
    Some(())
}

fn copy_bool(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<bool> {
    let value = reader.u8()?;
    if value > 1 {
        return None;
    }
    out.push(value);
    Some(value == 1)
}

fn nbt_payload_end(data: &[u8], at: usize, tag: u8, depth: usize) -> Option<usize> {
    if depth > 512 || at > data.len() {
        return None;
    }
    let fixed = |at: usize, len: usize| at.checked_add(len).filter(|end| *end <= data.len());
    match tag {
        1 => fixed(at, 1),
        2 => fixed(at, 2),
        3 => fixed(at, 4),
        4 => fixed(at, 8),
        5 => fixed(at, 4),
        6 => fixed(at, 8),
        7 => {
            let len = i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?);
            let len = usize::try_from(len).ok()?;
            fixed(at, 4)?
                .checked_add(len)
                .filter(|end| *end <= data.len())
        }
        8 => {
            let len = u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?) as usize;
            fixed(at, 2)?
                .checked_add(len)
                .filter(|end| *end <= data.len())
        }
        9 => {
            let element = *data.get(at)?;
            let len = i32::from_be_bytes(data.get(at + 1..at + 5)?.try_into().ok()?);
            let len = usize::try_from(len).ok()?;
            if len > 1_000_000 {
                return None;
            }
            let mut pos = at.checked_add(5)?;
            for _ in 0..len {
                pos = nbt_payload_end(data, pos, element, depth + 1)?;
            }
            Some(pos)
        }
        10 => {
            let mut pos = at;
            loop {
                let child = *data.get(pos)?;
                pos = pos.checked_add(1)?;
                if child == 0 {
                    return Some(pos);
                }
                let name_len =
                    u16::from_be_bytes(data.get(pos..pos + 2)?.try_into().ok()?) as usize;
                pos = pos.checked_add(2)?.checked_add(name_len)?;
                pos = nbt_payload_end(data, pos, child, depth + 1)?;
            }
        }
        11 => {
            let len = i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?);
            let len = usize::try_from(len).ok()?;
            let bytes = len.checked_mul(4)?;
            fixed(at, 4)?
                .checked_add(bytes)
                .filter(|end| *end <= data.len())
        }
        12 => {
            let len = i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?);
            let len = usize::try_from(len).ok()?;
            let bytes = len.checked_mul(8)?;
            fixed(at, 4)?
                .checked_add(bytes)
                .filter(|end| *end <= data.len())
        }
        _ => None,
    }
}

fn copy_nbt(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    let start = reader.at;
    let tag = reader.u8()?;
    let end = nbt_payload_end(reader.data, reader.at, tag, 0)?;
    reader.at = end;
    out.extend_from_slice(&reader.data[start..end]);
    Some(())
}

fn copy_filterable_string(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    copy_string(reader, out)?;
    if copy_bool(reader, out)? {
        copy_string(reader, out)?;
    }
    Some(())
}

fn copy_filterable_nbt(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    copy_nbt(reader, out)?;
    if copy_bool(reader, out)? {
        copy_nbt(reader, out)?;
    }
    Some(())
}

fn copy_registry_id(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
    registry: &str,
) -> Option<u32> {
    let id = reader.varint()?;
    let id = u32::try_from(id).ok()?;
    let mapped = direction.registry_id(registry, id)?;
    write_varint(mapped as i32, out);
    Some(mapped)
}

fn copy_holder_set(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
    registry: &str,
) -> Option<()> {
    let count = reader.varint()?;
    write_varint(count, out);
    if count == 0 {
        // Named holder set: the registry tag resource location follows.
        copy_string(reader, out)?;
        return Some(());
    }
    if count < 0 || count > 4096 {
        return None;
    }
    for _ in 1..count {
        copy_registry_id(reader, out, direction, registry)?;
    }
    Some(())
}

fn copy_block_state(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
) -> Option<()> {
    let id = reader.varint()?;
    let mapped = direction.block_state_id(u32::try_from(id).ok()?)?;
    write_varint(mapped as i32, out);
    Some(())
}

fn copy_item_stack(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
) -> Option<()> {
    let count = reader.varint()?;
    write_varint(count, out);
    if count <= 0 {
        return Some(());
    }
    let item = reader.varint()?;
    let mapped = direction.registry_id("ITEM", u32::try_from(item).ok()?)?;
    write_varint(mapped as i32, out);
    copy_component_patch(reader, out, direction)
}

/// `ItemStackTemplate` wire order is item id, count, component patch.
fn copy_item_template(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
) -> Option<()> {
    let item = reader.varint()?;
    let mapped = direction.registry_id("ITEM", u32::try_from(item).ok()?)?;
    write_varint(mapped as i32, out);
    let count = reader.varint()?;
    write_varint(count, out);
    copy_component_patch(reader, out, direction)
}

fn copy_component_patch(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
) -> Option<()> {
    let added = reader.varint()?;
    let removed = reader.varint()?;
    if !(0..=65_536).contains(&added) || !(0..=65_536).contains(&removed) {
        return None;
    }
    write_varint(added, out);
    write_varint(removed, out);
    for _ in 0..added {
        let id = reader.varint()?;
        let id = u32::try_from(id).ok()?;
        let key = direction.component_key(id)?;
        let mapped = direction.registry_id("DATA_COMPONENT_TYPE", id)?;
        write_varint(mapped as i32, out);
        copy_component_value(key, reader, out, direction)?;
    }
    for _ in 0..removed {
        let id = reader.varint()?;
        let id = u32::try_from(id).ok()?;
        let mapped = direction.registry_id("DATA_COMPONENT_TYPE", id)?;
        write_varint(mapped as i32, out);
    }
    Some(())
}

fn copy_optional_f32(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    if copy_bool(reader, out)? {
        copy_bytes(reader, out, 4)?;
    }
    Some(())
}

fn copy_optional_bool(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    if copy_bool(reader, out)? {
        copy_bool(reader, out)?;
    }
    Some(())
}

fn copy_int_list(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    let count = reader.varint()?;
    if !(0..=4096).contains(&count) {
        return None;
    }
    write_varint(count, out);
    for _ in 0..count {
        copy_bytes(reader, out, 4)?;
    }
    Some(())
}

fn copy_string_list(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    let count = reader.varint()?;
    if !(0..=4096).contains(&count) {
        return None;
    }
    write_varint(count, out);
    for _ in 0..count {
        copy_string(reader, out)?;
    }
    Some(())
}

fn copy_bool_list(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    let count = reader.varint()?;
    if !(0..=4096).contains(&count) {
        return None;
    }
    write_varint(count, out);
    for _ in 0..count {
        copy_bool(reader, out)?;
    }
    Some(())
}

fn copy_f32_list(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    copy_int_list(reader, out)
}

fn copy_firework_explosion(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    copy_bytes(reader, out, 1)?; // FireworkExplosion.Shape ordinal
    copy_int_list(reader, out)?;
    copy_int_list(reader, out)?;
    copy_bool(reader, out)?;
    copy_bool(reader, out)?;
    Some(())
}

fn copy_state_properties(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    let count = reader.varint()?;
    if !(0..=1024).contains(&count) {
        return None;
    }
    write_varint(count, out);
    for _ in 0..count {
        copy_string(reader, out)?;
        let exact = copy_bool(reader, out)?;
        if exact {
            copy_string(reader, out)?;
        } else {
            // RangedMatcher: optional min string, optional max string.
            if copy_bool(reader, out)? {
                copy_string(reader, out)?;
            }
            if copy_bool(reader, out)? {
                copy_string(reader, out)?;
            }
        }
    }
    Some(())
}

fn copy_data_component_matchers(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
) -> Option<()> {
    let exact = reader.varint()?;
    if !(0..=1024).contains(&exact) {
        return None;
    }
    write_varint(exact, out);
    for _ in 0..exact {
        let id = reader.varint()?;
        let id = u32::try_from(id).ok()?;
        let key = direction.component_key(id)?;
        let mapped = direction.registry_id("DATA_COMPONENT_TYPE", id)?;
        write_varint(mapped as i32, out);
        copy_component_value(key, reader, out, direction)?;
    }
    // Partial component predicates are keyed by a separate predicate-type
    // registry. Fail closed unless the matcher is empty.
    let partial = reader.varint()?;
    if partial != 0 {
        return None;
    }
    write_varint(0, out);
    Some(())
}

fn copy_block_predicate(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
) -> Option<()> {
    if copy_bool(reader, out)? {
        copy_holder_set(reader, out, direction, "BLOCK")?;
    }
    if copy_bool(reader, out)? {
        copy_state_properties(reader, out)?;
    }
    if copy_bool(reader, out)? {
        copy_nbt(reader, out)?;
    }
    copy_data_component_matchers(reader, out, direction)
}

fn copy_profile_properties(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    let count = reader.varint()?;
    if !(0..=4096).contains(&count) {
        return None;
    }
    write_varint(count, out);
    for _ in 0..count {
        copy_string(reader, out)?;
        copy_string(reader, out)?;
        if copy_bool(reader, out)? {
            copy_string(reader, out)?;
        }
    }
    Some(())
}

fn copy_profile(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    // Either<GameProfile, Partial>: boolean false => Partial, true => full.
    let full = copy_bool(reader, out)?;
    if full {
        copy_bytes(reader, out, 16)?; // UUID
        copy_string(reader, out)?; // name
        copy_profile_properties(reader, out)?;
    } else {
        if copy_bool(reader, out)? {
            copy_string(reader, out)?;
        }
        if copy_bool(reader, out)? {
            copy_bytes(reader, out, 16)?;
        }
        copy_profile_properties(reader, out)?;
    }
    // PlayerSkin.Patch: body, cape, elytra, model. Empty patch is the common
    // case; any present texture/model is not yet transcoded.
    for _ in 0..4 {
        if copy_bool(reader, out)? {
            return None;
        }
    }
    Some(())
}

fn copy_component_value(
    key: &str,
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
) -> Option<()> {
    let key = key.strip_prefix("minecraft:").unwrap_or(key);
    match key {
        // Unit codecs have an empty payload.
        "unbreakable" | "creative_slot_lock" | "intangible_projectile" | "glider" | "waxed" => {}
        "enchantment_glint_override" => {
            copy_bool(reader, out)?;
        }
        // VarInt scalar components.
        "max_stack_size"
        | "max_damage"
        | "damage"
        | "repair_cost"
        | "additional_trade_cost"
        | "ominous_bottle_amplifier"
        | "map_id"
        | "dye"
        | "base_color"
        | "wolf_collar"
        | "cat_collar"
        | "sheep_color"
        | "shulker_color"
        | "tropical_fish_base_color"
        | "tropical_fish_pattern_color"
        | "rarity"
        | "map_post_processing"
        | "fox_variant"
        | "salmon_size"
        | "parrot_variant"
        | "tropical_fish_pattern"
        | "mooshroom_variant"
        | "rabbit_variant"
        | "horse_variant"
        | "llama_variant"
        | "axolotl_variant"
        | "enchantable"
        | "instrument"
        | "jukebox_playable"
        | "provides_trim_material" => {
            reader.copy_varint(out)?;
        }
        "minimum_attack_charge" | "potion_duration_scale" => {
            copy_bytes(reader, out, 4)?;
        }
        "dyed_color" => {
            copy_bytes(reader, out, 4)?;
        }
        // Resource locations / plain strings.
        "item_model" | "tooltip_style" | "note_block_sound" | "lock" | "damage_resistant" => {
            copy_string(reader, out)?;
        }
        // Anonymous network NBT.
        "custom_data" | "bucket_entity_data" | "custom_name" | "item_name" => {
            copy_nbt(reader, out)?;
        }
        "lore" => {
            let count = reader.varint()?;
            if !(0..=1024).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_nbt(reader, out)?;
            }
        }
        "enchantments" | "stored_enchantments" => {
            let count = reader.varint()?;
            if !(0..=4096).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                // Enchantment registry order is identical across 26.2/26.3.
                reader.copy_varint(out)?;
                reader.copy_varint(out)?;
            }
        }
        "writable_book_content" => {
            let count = reader.varint()?;
            if !(0..=1024).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_filterable_string(reader, out)?;
            }
        }
        "written_book_content" => {
            copy_filterable_string(reader, out)?;
            copy_string(reader, out)?;
            reader.copy_varint(out)?;
            let count = reader.varint()?;
            if !(0..=1024).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_filterable_nbt(reader, out)?;
            }
            copy_bool(reader, out)?;
        }
        "container" => {
            let count = reader.varint()?;
            if !(0..=256).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                if copy_bool(reader, out)? {
                    copy_item_template(reader, out, direction)?;
                }
            }
        }
        "bundle_contents" | "charged_projectiles" => {
            let count = reader.varint()?;
            if !(0..=4096).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_item_template(reader, out, direction)?;
            }
        }
        "use_remainder" | "sulfur_cube_content" => {
            copy_item_template(reader, out, direction)?;
        }
        "can_place_on" | "can_break" => {
            let count = reader.varint()?;
            if !(0..=4096).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_block_predicate(reader, out, direction)?;
            }
        }
        "tool" => {
            let count = reader.varint()?;
            if !(0..=4096).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_holder_set(reader, out, direction, "BLOCK")?;
                copy_optional_f32(reader, out)?;
                copy_optional_bool(reader, out)?;
            }
            copy_bytes(reader, out, 4)?; // default mining speed
            reader.copy_varint(out)?; // damage per block
            copy_bool(reader, out)?; // can destroy blocks in creative
        }
        "repairable" => {
            copy_holder_set(reader, out, direction, "ITEM")?;
        }
        "firework_explosion" => copy_firework_explosion(reader, out)?,
        "fireworks" => {
            reader.copy_varint(out)?;
            let count = reader.varint()?;
            if !(0..=256).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_firework_explosion(reader, out)?;
            }
        }
        "lodestone_tracker" => {
            if copy_bool(reader, out)? {
                copy_string(reader, out)?;
                copy_bytes(reader, out, 8)?;
            }
            copy_bool(reader, out)?; // tracked
        }
        "trim" => {
            // Trim material and pattern dynamic registries keep their order.
            reader.copy_varint(out)?;
            reader.copy_varint(out)?;
        }
        "provides_banner_patterns" => {
            copy_holder_set(reader, out, direction, "BANNER_PATTERN")?;
        }
        "tooltip_display" => {
            copy_bool(reader, out)?;
            let count = reader.varint()?;
            if !(0..=1024).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_registry_id(reader, out, direction, "DATA_COMPONENT_TYPE")?;
            }
        }
        "custom_model_data" => {
            copy_f32_list(reader, out)?;
            copy_bool_list(reader, out)?;
            copy_string_list(reader, out)?;
            copy_int_list(reader, out)?;
        }
        "debug_stick_state" => {
            let count = reader.varint()?;
            if !(0..=4096).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_registry_id(reader, out, direction, "BLOCK")?;
                copy_string(reader, out)?;
            }
        }
        "entity_data" => {
            copy_registry_id(reader, out, direction, "ENTITY_TYPE")?;
            copy_nbt(reader, out)?;
        }
        "block_entity_data" => {
            copy_registry_id(reader, out, direction, "BLOCK_ENTITY_TYPE")?;
            copy_nbt(reader, out)?;
        }
        "suspicious_stew_effects" => {
            let count = reader.varint()?;
            if !(0..=1024).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                reader.copy_varint(out)?; // MobEffect holder id (unchanged)
                reader.copy_varint(out)?; // duration
            }
        }
        "block_state" => {
            let count = reader.varint()?;
            if !(0..=1024).contains(&count) {
                return None;
            }
            write_varint(count, out);
            for _ in 0..count {
                copy_string(reader, out)?;
                copy_string(reader, out)?;
            }
        }
        "profile" => copy_profile(reader, out)?,
        // Components with complex payloads that are not yet transcoded fail
        // closed instead of emitting corrupt bytes.
        _ => return None,
    }
    Some(())
}

pub(crate) fn remap_entity_metadata_payload(
    payload: &[u8],
    direction: CodecDirection,
) -> Option<Vec<u8>> {
    let mut reader = Reader::new(payload, 0);
    let mut out = Vec::with_capacity(payload.len());
    let id = reader.copy_varint(&mut out)?;
    if id < 0 {
        return None;
    }
    loop {
        let index = reader.u8()?;
        out.push(index);
        if index == 0xff {
            break;
        }
        let type_id = reader.varint()?;
        if !(0..=36).contains(&type_id) {
            return None;
        }
        write_varint(type_id, &mut out);
        match type_id {
            0 => copy_bytes(&mut reader, &mut out, 1)?,
            1 => {
                reader.copy_varint(&mut out)?;
            }
            2 => {
                reader.copy_varlong(&mut out)?;
            }
            3 => copy_bytes(&mut reader, &mut out, 4)?,
            4 => copy_string(&mut reader, &mut out)?,
            5 => copy_nbt(&mut reader, &mut out)?,
            6 => {
                if copy_bool(&mut reader, &mut out)? {
                    copy_nbt(&mut reader, &mut out)?;
                }
            }
            7 => copy_item_stack(&mut reader, &mut out, direction)?,
            8 => {
                copy_bool(&mut reader, &mut out)?;
            }
            9 => copy_bytes(&mut reader, &mut out, 12)?,
            10 => copy_bytes(&mut reader, &mut out, 8)?,
            11 => {
                if copy_bool(&mut reader, &mut out)? {
                    copy_bytes(&mut reader, &mut out, 8)?;
                }
            }
            12 => {
                reader.copy_varint(&mut out)?;
            }
            13 => {
                if copy_bool(&mut reader, &mut out)? {
                    return None;
                }
            }
            14 => copy_block_state(&mut reader, &mut out, direction)?,
            15 => {
                let id = reader.varint()?;
                if id < 0 {
                    return None;
                }
                if id == 0 {
                    write_varint(0, &mut out);
                } else {
                    let mapped = direction.block_state_id(id as u32)?;
                    write_varint(mapped as i32, &mut out);
                }
            }
            16 => return None,
            17 => {
                let count = reader.varint()?;
                if count != 0 {
                    return None;
                }
                write_varint(0, &mut out);
            }
            18 => {
                reader.copy_varint(&mut out)?;
                reader.copy_varint(&mut out)?;
                reader.copy_varint(&mut out)?;
            }
            19 => {
                reader.copy_varint(&mut out)?;
            }
            20 => {
                reader.copy_varint(&mut out)?;
            }
            21..=32 => {
                reader.copy_varint(&mut out)?;
            }
            33 => {
                if copy_bool(&mut reader, &mut out)? {
                    return None;
                }
            }
            34..=36 => {
                reader.copy_varint(&mut out)?;
            }
            _ => return None,
        }
    }
    if reader.at != payload.len() {
        return None;
    }
    Some(out)
}

pub(crate) struct PacketReader<'a>(pub(crate) Reader<'a>);

impl<'a> PacketReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self(Reader::new(data, 0))
    }

    pub(crate) fn remaining(&self) -> usize {
        self.0.remaining()
    }

    pub(crate) fn read_varint(&mut self) -> Option<i32> {
        self.0.varint()
    }

    pub(crate) fn copy_varint(&mut self, out: &mut Vec<u8>) -> Option<()> {
        self.0.copy_varint(out)?;
        Some(())
    }

    pub(crate) fn read_u8(&mut self) -> Option<u8> {
        self.0.u8()
    }

    pub(crate) fn copy_bytes(&mut self, out: &mut Vec<u8>, len: usize) -> Option<()> {
        copy_bytes(&mut self.0, out, len)
    }

    pub(crate) fn copy_item_stack(
        &mut self,
        out: &mut Vec<u8>,
        direction: CodecDirection,
    ) -> Option<()> {
        copy_item_stack(&mut self.0, out, direction)
    }
}
