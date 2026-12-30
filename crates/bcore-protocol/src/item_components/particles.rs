//! ParticleOptions is a registry-dispatched union. Even particles with no
//! option bytes need translation: 26.3 inserted three poplar leaf types.
use std::sync::OnceLock;

use super::{
    copy_block_state, copy_bool, copy_bytes, copy_item_template, write_varint, CodecDirection,
    Reader,
};

#[derive(serde::Deserialize)]
struct Catalog {
    jar_sha256_26_2: String,
    jar_sha256_26_3: String,
    keys_26_2: Vec<String>,
    keys_26_3: Vec<String>,
}

fn lookup(id: usize, direction: CodecDirection) -> Option<(&'static str, i32)> {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    let catalog = CATALOG.get_or_init(|| {
        let data: Catalog = serde_json::from_str(include_str!("../../data/particles_26_3.json"))
            .expect("pinned particle types");
        assert_eq!(data.jar_sha256_26_2, bcore_registry::SERVER_JAR_SHA256);
        assert_eq!(data.jar_sha256_26_3, bcore_registry::SERVER_JAR_SHA256_26_3);
        assert_eq!((data.keys_26_2.len(), data.keys_26_3.len()), (125, 128));
        data
    });
    let (from, to) = match direction {
        CodecDirection::To26_3 => (&catalog.keys_26_2, &catalog.keys_26_3),
        CodecDirection::To26_2 => (&catalog.keys_26_3, &catalog.keys_26_2),
    };
    let key = from.get(id)?;
    let mapped = to.iter().position(|other| other == key)?;
    Some((key, mapped as i32))
}

pub(super) fn copy_particle(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    direction: CodecDirection,
) -> Option<()> {
    let (name, target) = lookup(reader.varint()? as usize, direction)?;
    write_varint(target, out);
    match name {
        "block" | "block_marker" | "falling_dust" | "block_crumble" | "dust_pillar" => {
            copy_block_state(reader, out, direction)?;
        }
        "item" => copy_item_template(reader, out, direction)?,
        "geyser" | "geyser_plume" | "dragon_breath" | "entity_effect" | "tinted_leaves"
        | "flash" | "sculk_charge" => copy_bytes(reader, out, 4)?,
        "geyser_base" | "geyser_poof" | "dust" | "effect" | "instant_effect" => {
            copy_bytes(reader, out, 8)?
        }
        "dust_color_transition" => copy_bytes(reader, out, 12)?,
        "shriek" => {
            reader.copy_varint(out)?;
        }
        "trail" => {
            copy_bytes(reader, out, 28)?; // target Vec3 and RGB
            reader.copy_varint(out)?;
        }
        "vibration" => {
            match reader.copy_varint(out)? {
                0 => copy_bytes(reader, out, 8)?, // BlockPos
                1 => {
                    reader.copy_varint(out)?;
                    copy_bytes(reader, out, 4)?;
                } // entity and eye offset
                _ => return None,
            }
            reader.copy_varint(out)?;
        }
        // The probe only permits SimpleParticleType for the remaining pinned keys.
        _ => {}
    }
    Some(())
}

/// 777 moves the particle to the front, splits speed across three axes and
/// sends the count as VarInt followed by the randomization mode.
pub(crate) fn level_particles_26_3(payload: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader::new(payload, 0);
    let mut fields = Vec::with_capacity(56);
    copy_bool(&mut reader, &mut fields)?;
    copy_bool(&mut reader, &mut fields)?;
    copy_bytes(&mut reader, &mut fields, 3 * 8 + 3 * 4)?;
    let speed = reader.bytes(4)?;
    for _ in 0..3 {
        fields.extend_from_slice(speed);
    }
    let count = i32::from_be_bytes(reader.bytes(4)?.try_into().ok()?);
    if count < 0 {
        return None;
    }
    write_varint(count, &mut fields);
    fields.push(0); // DEFAULT
    let mut out = Vec::with_capacity(payload.len() + 10);
    copy_particle(&mut reader, &mut out, CodecDirection::To26_3)?;
    out.extend_from_slice(&fields);
    (reader.remaining() == 0).then_some(out)
}
