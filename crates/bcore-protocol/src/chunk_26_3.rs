//! Staged protocol 777 (Minecraft 26.3) `level_chunk_with_light` encoding.
//!
//! Wire layout is the same section/heightmap/light layout as 26.2, but the
//! palette IDs follow the authenticated 26.3 registries and the global palette
//! widths grow to 16 bits for 35,723 block states and 7 bits for 67 biomes.
//! The active 26.2 world/runtime path is unchanged; this codec translates a
//! 26.2-generated column by authenticated name/property mapping so protocol
//! 777 chunks can be validated against native 26.3 captures.

use std::io::{Cursor, Read};

use bcore_core::varint::encode_varint;
use bcore_registry::{
    registry_id, registry_id_26_3, registry_key, remap_block_state_26_2_to_26_3,
    remap_worldgen_biome_to_26_3, BIOME_COUNT_26_3, BLOCK_STATE_COUNT_26_3,
};
use bcore_worldgen::generation::FeatureBlockEntity;
use bcore_worldgen::lighting::ChunkLight;

use crate::chunk::{
    biome_palette_bits, block_palette_bits, state_flags, write_global_container, write_heightmap,
    write_paletted_container, ChunkColumn, PaletteKind, HEIGHTMAP_MOTION_BLOCKING,
    HEIGHTMAP_MOTION_BLOCKING_NO_LEAVES, HEIGHTMAP_WORLD_SURFACE, SECTION_BIOMES, SECTION_COUNT,
    SECTION_VOLUME, STATE_FLUID, STATE_NOT_AIR,
};
use crate::packet::{read_varint, write_packet, PacketError};
use crate::protocol::Packet;
use crate::protocol_26_3::PROTOCOL_26_3;

/// Global block palette width for 35,723 26.3 block states.
pub const DIRECT_BLOCK_BITS_26_3: u8 = 16;
/// Global biome palette width for 67 26.3 biomes.
pub const DIRECT_BIOME_BITS_26_3: u8 = 7;

pub fn block_palette_layout_26_3(len: usize) -> (PaletteKind, u8) {
    match block_palette_bits(len) {
        Some(0) => (PaletteKind::Single, 0),
        Some(bits) => (PaletteKind::Indirect, bits),
        None => (PaletteKind::Direct, DIRECT_BLOCK_BITS_26_3),
    }
}

pub fn biome_palette_layout_26_3(len: usize) -> (PaletteKind, u8) {
    match biome_palette_bits(len) {
        Some(0) => (PaletteKind::Single, 0),
        Some(bits) => (PaletteKind::Indirect, bits),
        None => (PaletteKind::Direct, DIRECT_BIOME_BITS_26_3),
    }
}

fn write_chunk_update_tag(out: &mut Vec<u8>, tag: &[u8]) {
    if tag == [10, 0] {
        out.push(0);
    } else {
        out.extend_from_slice(tag);
    }
}

fn write_bit_set(out: &mut Vec<u8>, bits: &[usize]) {
    let Some(&max) = bits.iter().max() else {
        encode_varint(0, out);
        return;
    };
    let mut bytes = vec![0u8; max / 8 + 1];
    for &bit in bits {
        bytes[bit / 8] |= 1u8 << (bit % 8);
    }
    encode_varint(bytes.len() as i32, out);
    out.extend_from_slice(&bytes);
}

fn write_light_arrays_26_3(out: &mut Vec<u8>, arrays: &[&[u8]]) {
    encode_varint(arrays.len() as i32, out);
    for bytes in arrays {
        encode_varint(bytes.len() as i32, out);
        out.extend_from_slice(bytes);
    }
}

fn encode_light_payload_26_3(column: &ChunkColumn, out: &mut Vec<u8>) {
    if let Some(light) = column.light() {
        write_native_light_payload_26_3(light, out);
        return;
    }
    let (sky_bits, empty_sky_bits) = column.lit_sections();
    let mut empty_block = sky_bits.clone();
    empty_block.extend_from_slice(&empty_sky_bits);
    empty_block.sort_unstable();
    write_bit_set(out, &sky_bits);
    write_bit_set(out, &[]);
    write_bit_set(out, &empty_sky_bits);
    write_bit_set(out, &empty_block);
    let sky: Vec<Vec<u8>> = sky_bits
        .iter()
        .map(|&index| column.sky_layer(index - 1))
        .collect();
    let sky_refs: Vec<&[u8]> = sky.iter().map(Vec::as_slice).collect();
    write_light_arrays_26_3(out, &sky_refs);
    write_light_arrays_26_3(out, &[]);
}

fn write_native_light_payload_26_3(light: &ChunkLight, out: &mut Vec<u8>) {
    let (mut sky_bits, mut block_bits, mut empty_sky, mut empty_block) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut sky, mut block): (Vec<&[u8]>, Vec<&[u8]>) = (Vec::new(), Vec::new());
    for (index, section) in light.sections.iter().enumerate() {
        if let Some(bytes) = &section.sky {
            if section.sky_empty {
                empty_sky.push(index);
            } else {
                sky_bits.push(index);
                sky.push(bytes.as_slice());
            }
        }
        if let Some(bytes) = &section.block {
            if section.block_empty {
                empty_block.push(index);
            } else {
                block_bits.push(index);
                block.push(bytes.as_slice());
            }
        }
    }
    write_bit_set(out, &sky_bits);
    write_bit_set(out, &block_bits);
    write_bit_set(out, &empty_sky);
    write_bit_set(out, &empty_block);
    write_light_arrays_26_3(out, &sky);
    write_light_arrays_26_3(out, &block);
}

fn block_entity_type_26_3(data: &bcore_worldgen::block_entity::BlockEntity) -> u32 {
    let source = data.type_id() as u32;
    let key = registry_key("BLOCK_ENTITY_TYPE", source).expect("26.2 block entity identity");
    let target = registry_id_26_3("BLOCK_ENTITY_TYPE", key).expect("26.3 block entity identity");
    target
}

fn feature_block_entity_type_26_3(data: &FeatureBlockEntity) -> Option<u32> {
    let name = data.full_data.get("id")?.as_str()?;
    let source = registry_id("BLOCK_ENTITY_TYPE", name)?;
    if source != data.type_id as u32 {
        return None;
    }
    registry_id_26_3("BLOCK_ENTITY_TYPE", name)
}

/// Encode the 26.3 `level_chunk_with_light` payload (without the packet id).
pub fn encode_payload_26_3(column: &ChunkColumn, x: i32, z: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(48 * 1024);
    out.extend_from_slice(&x.to_be_bytes());
    out.extend_from_slice(&z.to_be_bytes());

    encode_varint(3, &mut out);
    write_heightmap(&mut out, HEIGHTMAP_WORLD_SURFACE, &column.heightmap());
    write_heightmap(
        &mut out,
        HEIGHTMAP_MOTION_BLOCKING_NO_LEAVES,
        &column.heightmap_motion_blocking_no_leaves(),
    );
    write_heightmap(
        &mut out,
        HEIGHTMAP_MOTION_BLOCKING,
        &column.heightmap_motion_blocking(),
    );

    let states = column.states();
    let biomes = column.biomes();
    let flags = state_flags();
    let mut sections = Vec::with_capacity(SECTION_COUNT * 1024);
    for section in 0..SECTION_COUNT {
        let base = section * SECTION_VOLUME;
        let source_states = &states[base..base + SECTION_VOLUME];
        let wire_states: Vec<u32> = source_states
            .iter()
            .map(|&state| {
                remap_block_state_26_2_to_26_3(state).expect("26.2 state has a 26.3 mapping")
            })
            .collect();

        let mut palette: Vec<u32> = Vec::new();
        let mut indices = vec![0u16; SECTION_VOLUME];
        let mut block_count = 0i16;
        let mut fluid_count = 0i16;
        let mut last: Option<(u32, u16)> = None;
        for (i, &state) in source_states.iter().enumerate() {
            let bits = flags[state as usize];
            if bits & STATE_NOT_AIR != 0 {
                block_count += 1;
            }
            if bits & STATE_FLUID != 0 {
                fluid_count += 1;
            }
            let wire = wire_states[i];
            let idx = match last {
                Some((cached, idx)) if cached == wire => idx,
                _ => {
                    let idx = match palette.iter().position(|&value| value == wire) {
                        Some(position) => position as u16,
                        None => {
                            palette.push(wire);
                            (palette.len() - 1) as u16
                        }
                    };
                    last = Some((wire, idx));
                    idx
                }
            };
            indices[i] = idx;
        }

        sections.extend_from_slice(&block_count.to_be_bytes());
        sections.extend_from_slice(&fluid_count.to_be_bytes());
        match block_palette_layout_26_3(palette.len()) {
            (PaletteKind::Direct, _) => {
                write_global_container(&mut sections, DIRECT_BLOCK_BITS_26_3, &wire_states)
            }
            (_, bits) => write_paletted_container(&mut sections, bits, &palette, &indices),
        }

        let base_biome = section * SECTION_BIOMES;
        let source_biomes = &biomes[base_biome..base_biome + SECTION_BIOMES];
        let wire_biomes: [u32; SECTION_BIOMES] = std::array::from_fn(|i| {
            remap_worldgen_biome_to_26_3(source_biomes[i])
                .expect("worldgen biome has a 26.3 mapping")
        });
        let mut biome_palette: Vec<u32> = Vec::new();
        let mut biome_indices = vec![0u16; SECTION_BIOMES];
        for (i, &biome) in wire_biomes.iter().enumerate() {
            let idx = match biome_palette.iter().position(|&value| value == biome) {
                Some(position) => position as u16,
                None => {
                    biome_palette.push(biome);
                    (biome_palette.len() - 1) as u16
                }
            };
            biome_indices[i] = idx;
        }
        match biome_palette_layout_26_3(biome_palette.len()) {
            (PaletteKind::Direct, _) => {
                write_global_container(&mut sections, DIRECT_BIOME_BITS_26_3, &wire_biomes)
            }
            (_, bits) => {
                write_paletted_container(&mut sections, bits, &biome_palette, &biome_indices)
            }
        }
    }
    encode_varint(sections.len() as i32, &mut out);
    out.extend_from_slice(&sections);

    let block_entities = column.block_entities();
    let feature_block_entities = column.feature_block_entities();
    encode_varint(
        (block_entities.len() + feature_block_entities.len()) as i32,
        &mut out,
    );
    for (&(lx, y, lz), data) in block_entities {
        out.push(((lx << 4) | lz) as u8);
        out.extend_from_slice(&(y as i16).to_be_bytes());
        encode_varint(block_entity_type_26_3(data) as i32, &mut out);
        write_chunk_update_tag(&mut out, &crate::nbt::encode_block_entity_update(data));
    }
    for (&(lx, y, lz), data) in feature_block_entities {
        out.push(((lx << 4) | lz) as u8);
        out.extend_from_slice(&(y as i16).to_be_bytes());
        let type_id = feature_block_entity_type_26_3(data).expect("shared block-entity identity");
        encode_varint(type_id as i32, &mut out);
        write_chunk_update_tag(
            &mut out,
            &crate::nbt::encode_feature_block_entity_update(data),
        );
    }

    encode_light_payload_26_3(column, &mut out);
    out
}

/// Encode the complete framed 26.3 `level_chunk_with_light` packet.
pub fn encode_chunk_packet_26_3(column: &ChunkColumn, x: i32, z: i32) -> Vec<u8> {
    let mut frame = Vec::new();
    write_packet(
        &mut frame,
        Packet::PlayLevelChunkWithLight.id(PROTOCOL_26_3),
        &encode_payload_26_3(column, x, z),
    );
    frame
}

/// Structural decode of a 26.3 chunk payload for native validation/tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedSection26_3 {
    pub block_count: i16,
    pub fluid_count: i16,
    pub block_bits: u8,
    pub biome_bits: u8,
    pub block_states: Vec<u32>,
    pub biomes: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedChunk26_3 {
    pub x: i32,
    pub z: i32,
    pub heightmap_count: i32,
    pub sections: Vec<DecodedSection26_3>,
    pub block_entity_count: i32,
}

fn read_exact<const N: usize>(cur: &mut Cursor<&[u8]>) -> Result<[u8; N], PacketError> {
    let mut out = [0u8; N];
    cur.read_exact(&mut out)?;
    Ok(out)
}

fn read_i16(cur: &mut Cursor<&[u8]>) -> Result<i16, PacketError> {
    Ok(i16::from_be_bytes(read_exact::<2>(cur)?))
}

fn read_u16(cur: &mut Cursor<&[u8]>) -> Result<u16, PacketError> {
    Ok(u16::from_be_bytes(read_exact::<2>(cur)?))
}

fn read_i32(cur: &mut Cursor<&[u8]>) -> Result<i32, PacketError> {
    Ok(i32::from_be_bytes(read_exact::<4>(cur)?))
}

fn read_i64(cur: &mut Cursor<&[u8]>) -> Result<i64, PacketError> {
    Ok(i64::from_be_bytes(read_exact::<8>(cur)?))
}

fn skip_n<const N: usize>(cur: &mut Cursor<&[u8]>) -> Result<(), PacketError> {
    read_exact::<N>(cur)?;
    Ok(())
}

fn skip_nbt(cur: &mut Cursor<&[u8]>, tag: u8, depth: usize) -> Result<(), PacketError> {
    if depth > 512 {
        return Err(PacketError::Malformed("NBT nesting too deep"));
    }
    match tag {
        0 => Ok(()),
        1 => skip_n::<1>(cur),
        2 => skip_n::<2>(cur),
        3 => skip_n::<4>(cur),
        4 => skip_n::<8>(cur),
        5 => skip_n::<4>(cur),
        6 => skip_n::<8>(cur),
        7 => {
            let length = read_i32(cur)?;
            if length < 0 {
                return Err(PacketError::Malformed("negative NBT byte array"));
            }
            let mut buf = vec![0u8; length as usize];
            cur.read_exact(&mut buf)?;
            Ok(())
        }
        8 => {
            let length = read_u16(cur)? as usize;
            let mut buf = vec![0u8; length];
            cur.read_exact(&mut buf)?;
            Ok(())
        }
        9 => {
            let element = read_u8(cur)?;
            let length = read_i32(cur)?;
            if length < 0 || (element == 0 && length != 0) {
                return Err(PacketError::Malformed("invalid NBT list"));
            }
            for _ in 0..length {
                skip_nbt(cur, element, depth + 1)?;
            }
            Ok(())
        }
        10 => loop {
            let next = read_u8(cur)?;
            if next == 0 {
                return Ok(());
            }
            let name_len = read_u16(cur)? as usize;
            let mut name = vec![0u8; name_len];
            cur.read_exact(&mut name)?;
            skip_nbt(cur, next, depth + 1)?;
        },
        11 => {
            let length = read_i32(cur)?;
            if length < 0 {
                return Err(PacketError::Malformed("negative NBT int array"));
            }
            for _ in 0..length {
                skip_n::<4>(cur)?;
            }
            Ok(())
        }
        12 => {
            let length = read_i32(cur)?;
            if length < 0 {
                return Err(PacketError::Malformed("negative NBT long array"));
            }
            for _ in 0..length {
                skip_n::<8>(cur)?;
            }
            Ok(())
        }
        _ => Err(PacketError::Malformed("unknown NBT tag")),
    }
}

fn skip_named_nbt(cur: &mut Cursor<&[u8]>) -> Result<(), PacketError> {
    let tag = read_u8(cur)?;
    if tag == 0 {
        return Ok(());
    }
    let name_len = read_u16(cur)? as usize;
    let mut name = vec![0u8; name_len];
    cur.read_exact(&mut name)?;
    skip_nbt(cur, tag, 0)
}

fn read_u8(cur: &mut Cursor<&[u8]>) -> Result<u8, PacketError> {
    Ok(read_exact::<1>(cur)?[0])
}

fn unpack_value(bits: u8, longs: &[i64], index: usize) -> u32 {
    let per_long = 64 / bits as usize;
    let shift = (index % per_long) * bits as usize;
    let mask = if bits == 32 {
        u32::MAX as u64
    } else {
        (1u64 << bits) - 1
    };
    let word = longs[index / per_long] as u64;
    ((word >> shift) & mask) as u32
}

fn read_container(
    cur: &mut Cursor<&[u8]>,
    entries: usize,
    indirect_limit: u8,
    direct_bits: u8,
) -> Result<(u8, Vec<u32>), PacketError> {
    let bits = read_u8(cur)?;
    if bits == 0 {
        let single = read_varint(cur)?;
        if single < 0 {
            return Err(PacketError::Malformed("negative palette id"));
        }
        return Ok((0, vec![single as u32; entries]));
    }
    if bits > 32 {
        return Err(PacketError::Malformed("palette width above 32"));
    }
    let palette = if bits <= indirect_limit {
        let len = read_varint(cur)?;
        if len <= 0 || len as usize > entries.max(1) * 4 {
            return Err(PacketError::Malformed("invalid palette length"));
        }
        let mut values = Vec::with_capacity(len as usize);
        for _ in 0..len {
            let value = read_varint(cur)?;
            if value < 0 {
                return Err(PacketError::Malformed("negative palette value"));
            }
            values.push(value as u32);
        }
        Some(values)
    } else {
        if bits != direct_bits {
            return Err(PacketError::Malformed("unexpected direct palette width"));
        }
        None
    };
    let per_long = 64 / bits as usize;
    let long_count = entries.div_ceil(per_long);
    let mut longs = Vec::with_capacity(long_count);
    for _ in 0..long_count {
        longs.push(read_i64(cur)?);
    }
    let mut values = Vec::with_capacity(entries);
    match palette {
        Some(palette) => {
            for index in 0..entries {
                let unpacked = unpack_value(bits, &longs, index) as usize;
                let value = palette
                    .get(unpacked)
                    .ok_or(PacketError::Malformed("palette index out of range"))?;
                values.push(*value);
            }
        }
        None => {
            for index in 0..entries {
                values.push(unpack_value(bits, &longs, index));
            }
        }
    }
    Ok((bits, values))
}

/// Decode and validate one 26.3 chunk payload. Direct palette widths must be
/// exactly 16 (blocks) and 7 (biomes); all IDs must fit the 26.3 registries.
pub fn decode_payload_26_3(payload: &[u8]) -> Result<DecodedChunk26_3, PacketError> {
    let mut cur = Cursor::new(payload);
    let x = read_i32(&mut cur)?;
    let z = read_i32(&mut cur)?;
    let heightmap_count = read_varint(&mut cur)?;
    if !(1..=16).contains(&heightmap_count) {
        return Err(PacketError::Malformed("invalid heightmap count"));
    }
    for _ in 0..heightmap_count {
        let _kind = read_varint(&mut cur)?;
        let longs = read_varint(&mut cur)?;
        if longs < 0 || longs > 256 {
            return Err(PacketError::Malformed("invalid heightmap length"));
        }
        for _ in 0..longs {
            read_i64(&mut cur)?;
        }
    }
    let section_bytes = read_varint(&mut cur)?;
    if section_bytes <= 0 {
        return Err(PacketError::Malformed("invalid section byte length"));
    }
    let start = cur.position() as usize;
    let end = start
        .checked_add(section_bytes as usize)
        .filter(|end| *end <= payload.len())
        .ok_or(PacketError::Malformed("sections extend past payload"))?;
    let mut sections = Vec::with_capacity(SECTION_COUNT);
    while (cur.position() as usize) < end {
        let block_count = read_i16(&mut cur)?;
        let fluid_count = read_i16(&mut cur)?;
        let (block_bits, block_states) =
            read_container(&mut cur, SECTION_VOLUME, 8, DIRECT_BLOCK_BITS_26_3)?;
        let (biome_bits, biomes) =
            read_container(&mut cur, SECTION_BIOMES, 3, DIRECT_BIOME_BITS_26_3)?;
        if block_states
            .iter()
            .any(|&id| id as usize >= BLOCK_STATE_COUNT_26_3)
        {
            return Err(PacketError::Malformed("26.3 block state id out of range"));
        }
        if biomes.iter().any(|&id| id as usize >= BIOME_COUNT_26_3) {
            return Err(PacketError::Malformed("26.3 biome id out of range"));
        }
        sections.push(DecodedSection26_3 {
            block_count,
            fluid_count,
            block_bits,
            biome_bits,
            block_states,
            biomes,
        });
    }
    if cur.position() as usize != end {
        return Err(PacketError::Malformed("section length mismatch"));
    }
    let block_entity_count = read_varint(&mut cur)?;
    if block_entity_count < 0 {
        return Err(PacketError::Malformed("negative block entity count"));
    }
    for _ in 0..block_entity_count {
        let _packed_xz = read_u8(&mut cur)?;
        let _y = read_i16(&mut cur)?;
        let type_id = read_varint(&mut cur)?;
        if type_id < 0 || type_id >= 64 {
            return Err(PacketError::Malformed("invalid block entity type"));
        }
        skip_named_nbt(&mut cur)?;
    }
    let mut masks = Vec::with_capacity(4);
    for _ in 0..4 {
        let length = read_varint(&mut cur)?;
        if !(0..=64).contains(&length) {
            return Err(PacketError::Malformed("invalid light bitset length"));
        }
        let mut data = vec![0u8; length as usize];
        cur.read_exact(&mut data)?;
        masks.push(data);
    }
    let mask_bits = |bytes: &[u8]| -> usize { bytes.iter().map(|b| b.count_ones() as usize).sum() };
    for (mask_index, expected_label) in [(0usize, "sky"), (1, "block")] {
        let arrays = read_varint(&mut cur)?;
        if arrays < 0 || arrays as usize != mask_bits(&masks[mask_index]) {
            return Err(PacketError::Malformed(
                "light array count differs from mask",
            ));
        }
        let _ = expected_label;
        for _ in 0..arrays {
            let length = read_varint(&mut cur)?;
            if !(0..=2048).contains(&length) {
                return Err(PacketError::Malformed("invalid light array length"));
            }
            let mut data = vec![0u8; length as usize];
            cur.read_exact(&mut data)?;
        }
    }
    if cur.position() as usize != payload.len() {
        return Err(PacketError::Malformed("trailing chunk payload"));
    }
    Ok(DecodedChunk26_3 {
        x,
        z,
        heightmap_count,
        sections,
        block_entity_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bcore_registry::{block_state, vanilla_26_3};

    #[test]
    fn protocol_777_palette_widths_fit_the_26_3_registries() {
        assert_eq!(DIRECT_BLOCK_BITS_26_3, 16);
        assert_eq!(DIRECT_BIOME_BITS_26_3, 7);
        assert!((1usize << DIRECT_BLOCK_BITS_26_3) >= BLOCK_STATE_COUNT_26_3);
        assert!((1usize << (DIRECT_BLOCK_BITS_26_3 - 1)) < BLOCK_STATE_COUNT_26_3);
        assert!((1usize << DIRECT_BIOME_BITS_26_3) >= BIOME_COUNT_26_3);
        assert!((1usize << (DIRECT_BIOME_BITS_26_3 - 1)) < BIOME_COUNT_26_3);
        assert_eq!(block_palette_layout_26_3(1), (PaletteKind::Single, 0));
        assert_eq!(block_palette_layout_26_3(2), (PaletteKind::Indirect, 4));
        assert_eq!(block_palette_layout_26_3(256), (PaletteKind::Indirect, 8));
        assert_eq!(block_palette_layout_26_3(257), (PaletteKind::Direct, 16));
        assert_eq!(biome_palette_layout_26_3(1), (PaletteKind::Single, 0));
        assert_eq!(biome_palette_layout_26_3(8), (PaletteKind::Indirect, 3));
        assert_eq!(biome_palette_layout_26_3(9), (PaletteKind::Direct, 7));
    }

    #[test]
    fn flat_26_3_chunk_remaps_states_biomes_and_decodes_cleanly() {
        let column = ChunkColumn::flat();
        let payload = encode_payload_26_3(&column, 3, -7);
        let decoded = decode_payload_26_3(&payload).expect("decode 26.3 flat chunk");
        assert_eq!((decoded.x, decoded.z), (3, -7));
        assert_eq!(decoded.heightmap_count, 3);
        assert_eq!(decoded.sections.len(), SECTION_COUNT);
        assert_eq!(decoded.block_entity_count, 0);
        let registry = vanilla_26_3();
        let names: std::collections::BTreeSet<&str> = decoded
            .sections
            .iter()
            .flat_map(|section| section.block_states.iter())
            .map(|&id| registry.states[id as usize].name.as_str())
            .collect();
        assert!(names.contains("minecraft:air"));
        assert!(names.contains("minecraft:bedrock"));
        assert!(names.contains("minecraft:dirt"));
        assert!(names.contains("minecraft:grass_block"));
        let biome_names: std::collections::BTreeSet<&str> = decoded
            .sections
            .iter()
            .flat_map(|section| section.biomes.iter())
            .map(|&id| registry.registries["BIOME"][id as usize].key.as_str())
            .collect();
        assert_eq!(
            biome_names.into_iter().collect::<Vec<_>>(),
            vec!["minecraft:plains"]
        );

        let frame = encode_chunk_packet_26_3(&column, 3, -7);
        let mut cur = Cursor::new(frame.as_slice());
        let (id, body) = crate::packet::read_frame(&mut cur).expect("frame");
        assert_eq!(id, Packet::PlayLevelChunkWithLight.id(PROTOCOL_26_3));
        assert_eq!(id, 46);
        assert_eq!(body, payload);
    }

    #[test]
    fn direct_palettes_use_16_block_bits_and_7_biome_bits() {
        let mut states =
            vec![block_state::AIR; crate::chunk::COLUMNS * crate::chunk::WORLD_HEIGHT as usize];
        for (index, slot) in states.iter_mut().take(SECTION_VOLUME).enumerate() {
            *slot = (index % 300) as u32;
        }
        let mut biomes = vec![0u32; SECTION_COUNT * SECTION_BIOMES];
        for (index, biome) in biomes.iter_mut().take(SECTION_BIOMES).enumerate() {
            *biome = (index % 20) as u32;
        }
        let column = ChunkColumn::from_parts(states, biomes);
        let payload = encode_payload_26_3(&column, 0, 0);
        let decoded = decode_payload_26_3(&payload).expect("direct palette decode");
        let first = &decoded.sections[0];
        assert_eq!(first.block_bits, DIRECT_BLOCK_BITS_26_3);
        assert_eq!(first.biome_bits, DIRECT_BIOME_BITS_26_3);
        assert_eq!(first.block_states.len(), SECTION_VOLUME);
        for (index, &wire) in first.block_states.iter().enumerate() {
            let source = (index % 300) as u32;
            assert_eq!(
                wire,
                remap_block_state_26_2_to_26_3(source).expect("mapped")
            );
        }
        for (index, &wire) in first.biomes.iter().enumerate() {
            assert_eq!(
                wire,
                remap_worldgen_biome_to_26_3((index % 20) as u32).expect("mapped")
            );
        }
    }
}
