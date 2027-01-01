//! Strict field types and world identity shared by gameplay save files.
use std::collections::BTreeMap;
use std::io;

use bcore_worldgen::structure::template::Nbt;

use super::invalid;
use crate::chunk_store::ChunkStoreVersion;

pub(crate) type Fields = BTreeMap<String, Nbt>;

pub(crate) trait Tags {
    fn required(&self, name: &str) -> io::Result<&Nbt>;
    fn int(&self, name: &str) -> io::Result<i32>;
    fn short(&self, name: &str) -> io::Result<i32>;
    fn long(&self, name: &str) -> io::Result<i64>;
    fn float(&self, name: &str) -> io::Result<f32>;
    fn boolean(&self, name: &str) -> io::Result<bool>;
    fn double(&self, name: &str) -> io::Result<f64>;
}

impl Tags for Fields {
    fn required(&self, name: &str) -> io::Result<&Nbt> {
        self.get(name).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("missing NBT field {name}"),
            )
        })
    }

    fn int(&self, name: &str) -> io::Result<i32> {
        match self.required(name)? {
            Nbt::Int(v) => Ok(*v),
            _ => Err(invalid("expected Int field")),
        }
    }

    fn short(&self, name: &str) -> io::Result<i32> {
        match self.required(name)? {
            Nbt::Short(v) => Ok(i32::from(*v)),
            _ => Err(invalid("expected Short field")),
        }
    }

    fn long(&self, name: &str) -> io::Result<i64> {
        match self.required(name)? {
            Nbt::Long(v) => Ok(*v),
            _ => Err(invalid("expected Long field")),
        }
    }

    fn float(&self, name: &str) -> io::Result<f32> {
        match self.required(name)? {
            Nbt::Float(v) if v.is_finite() => Ok(*v),
            _ => Err(invalid("expected finite Float field")),
        }
    }

    fn boolean(&self, name: &str) -> io::Result<bool> {
        match self.required(name)? {
            Nbt::Byte(v @ 0..=1) => Ok(*v == 1),
            _ => Err(invalid("expected boolean Byte field")),
        }
    }

    fn double(&self, name: &str) -> io::Result<f64> {
        match self.required(name)? {
            Nbt::Double(v) if v.is_finite() => Ok(*v),
            _ => Err(invalid("expected finite Double field")),
        }
    }
}

pub(crate) fn identity(version: ChunkStoreVersion, seed: i64) -> Fields {
    Fields::from([
        ("schema".into(), Nbt::Int(1)),
        ("seed".into(), Nbt::Long(seed)),
        (
            "registry".into(),
            Nbt::ByteArray(
                version
                    .registry_fingerprint()
                    .into_iter()
                    .map(|b| b as i8)
                    .collect(),
            ),
        ),
    ])
}
