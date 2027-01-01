//! Named-root, gzip-compressed NBT for gameplay files. Bounds apply to both
//! compressed input and the expanded data, before allocating collections.
use std::collections::BTreeMap;
use std::io::{self, Read, Write};

use bcore_worldgen::structure::template::Nbt;
use flate2::{bufread::GzDecoder, write::GzEncoder, Compression};

mod fields;
pub(crate) use fields::{identity, Fields, Tags};

const MAX_EXPANDED: usize = 4 * 1024 * 1024;
pub(crate) const MAX_COMPRESSED: usize = MAX_EXPANDED + 64 * 1024;
// An effect can have a hidden instance for each weaker amplifier.
const MAX_DEPTH: usize = 264;
const MAX_NODES: usize = 200_000;

pub(crate) fn invalid(detail: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, detail)
}

fn bounded(input: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("NBT exceeds the size limit"));
    }
    Ok(bytes)
}

pub(crate) fn read(input: impl Read) -> io::Result<Nbt> {
    let compressed = bounded(input, MAX_COMPRESSED)?;
    let mut decoder = GzDecoder::new(compressed.as_slice());
    let raw = bounded(&mut decoder, MAX_EXPANDED)?;
    if !decoder.get_ref().is_empty() {
        return Err(invalid("trailing data after compressed NBT"));
    }
    named_root(&raw)
}

pub(crate) fn encode(root: &Nbt) -> io::Result<Vec<u8>> {
    if !matches!(root, Nbt::Compound(_)) {
        return Err(invalid("expected root compound"));
    }
    let raw =
        super::encode_typed_nbt(root).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if raw.len() + 2 > MAX_EXPANDED {
        return Err(invalid("encoded NBT exceeds the size limit"));
    }
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(&[super::TAG_COMPOUND, 0, 0])?;
    gz.write_all(&raw[1..])?;
    gz.finish()
}

fn named_root(bytes: &[u8]) -> io::Result<Nbt> {
    let mut reader = Reader {
        bytes,
        remaining: MAX_NODES,
    };
    if reader.take::<3>()? != [super::TAG_COMPOUND, 0, 0] {
        return Err(invalid("expected empty-name NBT compound"));
    }
    let root = reader.tag(super::TAG_COMPOUND, 0)?;
    if !reader.bytes.is_empty() {
        return Err(invalid("trailing NBT fields"));
    }
    Ok(root)
}

struct Reader<'a> {
    bytes: &'a [u8],
    remaining: usize,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut data = [0; N];
        self.bytes.read_exact(&mut data)?;
        Ok(data)
    }

    fn string(&mut self) -> io::Result<String> {
        let size = usize::from(u16::from_be_bytes(self.take()?));
        let (text, rest) = self
            .bytes
            .split_at_checked(size)
            .ok_or_else(|| invalid("truncated NBT string"))?;
        self.bytes = rest;
        let s = cesu8::from_java_cesu8(text).map_err(|_| invalid("invalid modified UTF-8"))?;
        if cesu8::to_java_cesu8(&s).as_ref() != text {
            return Err(invalid("noncanonical modified UTF-8"));
        }
        Ok(s.into_owned())
    }

    fn length(&mut self, width: usize) -> io::Result<usize> {
        let count = u32::from_be_bytes(self.take()?) as usize;
        if count > self.bytes.len() / width {
            return Err(invalid("invalid NBT collection length"));
        }
        Ok(count)
    }

    fn tag(&mut self, kind: u8, depth: usize) -> io::Result<Nbt> {
        if depth > MAX_DEPTH || self.remaining == 0 {
            return Err(invalid("NBT nesting or node limit exceeded"));
        }
        self.remaining -= 1;
        Ok(match kind {
            1 => Nbt::Byte(self.take::<1>()?[0] as i8),
            2 => Nbt::Short(i16::from_be_bytes(self.take()?)),
            3 => Nbt::Int(i32::from_be_bytes(self.take()?)),
            4 => Nbt::Long(i64::from_be_bytes(self.take()?)),
            5 => Nbt::Float(f32::from_be_bytes(self.take()?)),
            6 => Nbt::Double(f64::from_be_bytes(self.take()?)),
            7 => {
                let len = self.length(1)?;
                let (data, rest) = self.bytes.split_at(len);
                self.bytes = rest;
                Nbt::ByteArray(data.iter().map(|&b| b as i8).collect())
            }
            8 => Nbt::String(self.string()?),
            9 => {
                let element_type = self.take::<1>()?[0];
                let len = self.length(1)?;
                if len > self.remaining || element_type > 12 || element_type == 0 && len != 0 {
                    return Err(invalid("invalid NBT list"));
                }
                let mut values = Vec::new();
                for _ in 0..len {
                    values.push(self.tag(element_type, depth + 1)?);
                }
                Nbt::List {
                    element_type,
                    values,
                }
            }
            10 => {
                let mut fields = BTreeMap::new();
                loop {
                    let child = self.take::<1>()?[0];
                    if child == 0 {
                        break;
                    }
                    let name = self.string()?;
                    if fields.insert(name, self.tag(child, depth + 1)?).is_some() {
                        return Err(invalid("duplicate NBT field"));
                    }
                }
                Nbt::Compound(fields)
            }
            11 => Nbt::IntArray(
                (0..self.length(4)?)
                    .map(|_| self.take().map(i32::from_be_bytes))
                    .collect::<io::Result<_>>()?,
            ),
            12 => Nbt::LongArray(
                (0..self.length(8)?)
                    .map(|_| self.take().map(i64::from_be_bytes))
                    .collect::<io::Result<_>>()?,
            ),
            _ => return Err(invalid("unknown NBT type")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_widths_and_java_strings_round_trip_through_one_gzip_member() {
        let root = Nbt::Compound(BTreeMap::from([
            ("🌻\0".into(), Nbt::String("Игра\0🐝".into())),
            ("a".into(), Nbt::Byte(-1)),
            ("b".into(), Nbt::Short(-19)),
            ("c".into(), Nbt::Int(2)),
            ("d".into(), Nbt::Long(i64::MIN)),
            ("e".into(), Nbt::Float(3.25)),
            ("f".into(), Nbt::Double(-0.25)),
            ("g".into(), Nbt::ByteArray(vec![0, -1])),
            ("h".into(), Nbt::IntArray(vec![i32::MIN, 0, i32::MAX])),
            ("i".into(), Nbt::LongArray(vec![0, i64::MAX])),
            (
                "j".into(),
                Nbt::List {
                    element_type: 2,
                    values: vec![Nbt::Short(127)],
                },
            ),
        ]));
        let mut bytes = encode(&root).unwrap();
        assert_eq!(read(bytes.as_slice()).unwrap(), root);
        for n in 0..bytes.len() {
            assert!(read(&bytes[..n]).is_err(), "prefix {n}");
        }
        bytes.push(0);
        assert!(read(bytes.as_slice()).is_err());
        bytes.pop();
        let crc = bytes.len() - 8;
        bytes[crc] ^= 1;
        assert!(read(bytes.as_slice()).is_err());
    }

    #[test]
    fn malformed_lists_strings_compounds_and_depth_are_rejected() {
        for payload in [
            &[0, 0][..],
            &[1, 0, 0, 0, 1, 0, 0, 0, 0],
            &[8, 0, 0, 0, 1, 0, 0],
            &[8, 0, 0, 0, 1, 255, 0],
            &[9, 0, 0, 0, 0, 0, 0, 1, 0],
            &[9, 0, 0, 13, 0, 0, 0, 0, 0],
            &[11, 0, 0, 255, 255, 255, 255, 0],
            &[12, 0, 0, 127, 255, 255, 255, 0],
            &[13, 0, 0, 0],
        ] {
            assert!(named_root(&[&[10, 0, 0], payload].concat()).is_err());
        }
        let mut deep = [10, 0, 0].repeat(MAX_DEPTH + 2);
        deep.extend(vec![0; MAX_DEPTH + 2]);
        assert!(named_root(&deep).is_err());
        assert!(bounded(&[0; 11][..], 10).is_err());
    }
}
