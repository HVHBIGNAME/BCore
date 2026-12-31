//! Only admitted offline profiles can participate in a gameplay save.
use std::fs::File;
use std::io;
use std::path::PathBuf;

use super::{invalid, Key, SaveProfiles, Snapshot};
use crate::chunk_store::{directory, ChunkStore, ChunkStoreError, SaveBatch};
use crate::nbt::file;
use crate::world_state::WorldError;

impl Key {
    pub(crate) fn path(self, store: &ChunkStore, create: bool) -> io::Result<PathBuf> {
        if self.0[6] >> 4 != 3 || self.0[8] >> 6 != 2 {
            return Err(invalid("expected an offline player UUID"));
        }
        let players = directory(store.root(), "players", create)?;
        Ok(directory(&players, "data", create)?.join(format!("{self}.dat")))
    }

    pub(crate) fn validate(self, store: &ChunkStore, seed: i64, bytes: &[u8]) -> io::Result<()> {
        Snapshot::decode(&file::read(bytes)?, store.version(), seed, self).map(drop)
    }
}

pub(super) fn read(store: &ChunkStore, seed: i64, key: Key) -> io::Result<Option<Snapshot>> {
    let open = || {
        let path = key.path(store, false)?;
        if !path.symlink_metadata()?.is_file() {
            return Err(invalid("expected a regular player file"));
        }
        File::open(path)
    };
    match open() {
        Ok(input) => Snapshot::decode(&file::read(input)?, store.version(), seed, key).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl SaveProfiles {
    /// Reject a bad player file before touching any related terrain. Only the
    /// journal commit can publish a file, including on a clean shutdown.
    pub(in crate::blocks) fn write_with(
        &self,
        store: Option<&ChunkStore>,
        seed: i64,
        stage: impl FnOnce(&mut SaveBatch<'_>) -> Result<(), WorldError>,
    ) -> Result<(), WorldError> {
        let Some(store) = store else { return Ok(()) };
        let mut save = SaveBatch::begin(store, seed)?;
        for (&key, profile) in &self.0 {
            let bytes = profile
                .encode(store.version(), seed, key)
                .and_then(|tag| file::encode(&tag))
                .map_err(|e| WorldError::PlayerData(e.into()))?;
            save.player(key, &bytes).map_err(|error| match error {
                ChunkStoreError::Io(e) => WorldError::PlayerData(e.into()),
                other => WorldError::from(other),
            })?;
        }
        stage(&mut save)?;
        save.commit()?;
        Ok(())
    }
}
