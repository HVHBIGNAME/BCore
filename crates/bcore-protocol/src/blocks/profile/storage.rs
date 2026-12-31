//! Each replacement is prepared and synced next to the existing player file.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{invalid, Key, SaveProfiles, Snapshot};
use crate::chunk_store::ChunkStore;
use crate::nbt::file;
use crate::world_state::WorldError;

const DIRECTORY: [&str; 2] = ["players", "data"];

fn directory(store: &ChunkStore, create: bool) -> io::Result<PathBuf> {
    let mut path = store.root().to_owned();
    for name in DIRECTORY {
        path.push(name);
        if create {
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        if !path.symlink_metadata()?.is_dir() {
            return Err(invalid("player directory must be a real directory"));
        }
    }
    Ok(path)
}

fn read_at(path: &Path, store: &ChunkStore, seed: i64, key: Key) -> io::Result<Snapshot> {
    if !path.symlink_metadata()?.is_file() {
        return Err(invalid("expected a regular player file"));
    }
    let tag = file::read(File::open(path)?)?;
    Snapshot::decode(&tag, store.version(), seed, key)
}

pub(super) fn read(store: &ChunkStore, seed: i64, key: Key) -> io::Result<Option<Snapshot>> {
    let result = directory(store, false)
        .and_then(|dir| read_at(&dir.join(format!("{key}.dat")), store, seed, key));
    match result {
        Ok(saved) => Ok(Some(saved)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

struct Prepared {
    temp: PathBuf,
    path: PathBuf,
}

impl Prepared {
    fn new(path: PathBuf, bytes: &[u8]) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let temp = path.with_extension(format!(
            "dat.{}.{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let prepared = Self { temp, path };
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(prepared)
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temp);
    }
}

impl SaveProfiles {
    /// Preflight every destination before saving any associated chest changes.
    /// A bad player file must never be overwritten as a default inventory.
    pub(in crate::blocks) fn write_with(
        &self,
        store: Option<&ChunkStore>,
        seed: i64,
        write_chunks: impl FnOnce() -> Result<(), WorldError>,
    ) -> Result<(), WorldError> {
        let Some(store) = store.filter(|_| !self.is_empty()) else {
            return write_chunks();
        };
        let prepare = || -> io::Result<Vec<Prepared>> {
            let mut prepared = Vec::with_capacity(self.0.len());
            let dir = directory(store, true)?;
            for (&key, profile) in &self.0 {
                let path = dir.join(format!("{key}.dat"));
                match read_at(&path, store, seed, key) {
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
                let tag = profile.encode(store.version(), seed, key)?;
                let bytes = file::encode(&tag)?;
                prepared.push(Prepared::new(path, &bytes)?);
            }
            Ok(prepared)
        };
        let files = prepare().map_err(|e| WorldError::PlayerData(e.into()))?;
        write_chunks()?;
        for file in &files {
            fs::rename(&file.temp, &file.path).map_err(|e| WorldError::PlayerData(e.into()))?;
        }
        #[cfg(unix)]
        File::open(files[0].path.parent().expect("player directory"))
            .and_then(|dir| dir.sync_all())
            .map_err(|e| WorldError::PlayerData(e.into()))?;
        Ok(())
    }
}
