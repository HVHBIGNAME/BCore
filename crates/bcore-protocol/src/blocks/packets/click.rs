//! Client changes and carried stacks are predictions. Validate and translate
//! the complete HashedStack wire format, then queue only the player's intent.
use std::collections::BTreeSet;
use std::io::Cursor;

use super::{bounded, bytes, encode_varint, PacketError};
use crate::protocol::ProtocolVersion;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickKind {
    Pickup,
    QuickMove,
    Swap,
    Clone,
    Throw,
    QuickCraft,
    PickupAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Click {
    pub window: i32,
    pub state: i32,
    pub slot: i16,
    pub button: u8,
    pub kind: ClickKind,
}

/// Copy the original bytes between registry IDs. The 32-bit component hashes
/// are opaque here; the server never uses them to create or modify stacks.
#[derive(Default)]
pub(super) struct Translation {
    bytes: Vec<u8>,
    copied: usize,
}

fn registry(
    input: &mut Cursor<&[u8]>,
    version: ProtocolVersion,
    mapping: &mut Option<&mut Translation>,
    name: &str,
) -> Result<u32, PacketError> {
    let at = input.position() as usize;
    let id = bounded(input, i32::MAX, "invalid predicted registry id")? as u32;
    if let Some(out) = mapping {
        let legacy = bcore_registry::remap_registry_id_26_3_to_26_2(name, id)
            .ok_or(PacketError::Malformed("unmapped predicted registry id"))?;
        out.bytes
            .extend_from_slice(&input.get_ref()[out.copied..at]);
        encode_varint(legacy as i32, &mut out.bytes);
        out.copied = input.position() as usize;
    } else {
        let source = match version {
            ProtocolVersion::V26_2 => bcore_registry::vanilla(),
            ProtocolVersion::V26_3 => bcore_registry::vanilla_26_3(),
        };
        if id as usize >= source.registries[name].len() {
            return Err(PacketError::Malformed("unknown predicted registry id"));
        }
    }
    Ok(id)
}

fn prediction(
    input: &mut Cursor<&[u8]>,
    version: ProtocolVersion,
    mapping: &mut Option<&mut Translation>,
) -> Result<(), PacketError> {
    match bytes::<1>(input)?[0] {
        0 => return Ok(()),
        1 => {}
        _ => return Err(PacketError::Malformed("invalid predicted stack flag")),
    }
    if registry(input, version, mapping, "ITEM")? == 0 {
        return Err(PacketError::Malformed("air in present predicted stack"));
    }
    if bounded(input, 99, "invalid predicted stack count")? == 0 {
        return Err(PacketError::Malformed("zero count for present stack"));
    }
    let mut ids = BTreeSet::new();
    for added in [true, false] {
        let entries = bounded(input, 128, "too many predicted components")?;
        for _ in 0..entries {
            if !ids.insert(registry(input, version, mapping, "DATA_COMPONENT_TYPE")?) {
                return Err(PacketError::Malformed("duplicate predicted component"));
            }
            if added {
                bytes::<4>(input)?;
            }
        }
    }
    Ok(())
}

pub(super) fn decode(
    input: &mut Cursor<&[u8]>,
    version: ProtocolVersion,
    mut mapping: Option<&mut Translation>,
) -> Result<Click, PacketError> {
    let window = bounded(input, i32::MAX, "invalid window id")?;
    let state = bounded(input, 32767, "invalid menu state id")?;
    let slot = i16::from_be_bytes(bytes(input)?);
    let button = bytes::<1>(input)?[0];
    let kind = match bounded(input, 6, "unknown container input")? {
        0 => ClickKind::Pickup,
        1 => ClickKind::QuickMove,
        2 => ClickKind::Swap,
        3 => ClickKind::Clone,
        4 => ClickKind::Throw,
        5 => ClickKind::QuickCraft,
        _ => ClickKind::PickupAll,
    };
    let count = bounded(input, 128, "too many predicted slots")?;
    let mut seen = BTreeSet::new();
    for _ in 0..count {
        let index = i16::from_be_bytes(bytes(input)?);
        if index < 0 || !seen.insert(index) {
            return Err(PacketError::Malformed("invalid predicted slot"));
        }
        prediction(input, version, &mut mapping)?;
    }
    prediction(input, version, &mut mapping)?;
    Ok(Click {
        window,
        state,
        slot,
        button,
        kind,
    })
}

pub(crate) fn remap_click_26_3(data: &[u8]) -> Option<Vec<u8>> {
    let mut input = Cursor::new(data);
    let mut mapping = Translation::default();
    decode(&mut input, ProtocolVersion::V26_3, Some(&mut mapping)).ok()?;
    if input.position() as usize != data.len() {
        return None;
    }
    mapping.bytes.extend_from_slice(&data[mapping.copied..]);
    Some(mapping.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_predictions_and_oversized_maps_fail_closed() {
        for prediction in [
            &[129, 1, 0][..],
            &[2, 0, 9, 0, 0, 9, 0, 0],
            &[1, 255, 255, 0, 0],
            &[0, 2],
            &[0, 1, 1, 0, 0, 0],
            &[0, 1, 1, 1, 1, 6, 0, 0, 0, 0, 1, 6],
        ] {
            let bytes = [&[0, 1, 0, 36, 0, 0][..], prediction].concat();
            assert!(remap_click_26_3(&bytes).is_none());
            assert!(super::super::parse(super::super::SB_CONTAINER_CLICK, &bytes).is_err());
        }
    }
}
