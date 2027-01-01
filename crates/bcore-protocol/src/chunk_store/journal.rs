//! Redo journal for one gameplay snapshot. The directory rename publishes the
//! entire set. A staged file may disappear only by becoming its final file.
//! Recovery checks every remaining source and destination before the first move.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ChunkColumn, ChunkStore, ChunkStoreError, WorldMetadata};
use crate::blocks::{DropSnapshot, ProfileKey};
use crate::game_rules::SettingsSnapshot;

#[cfg(test)]
mod tests;

const STAGING: &str = ".bcore-save-v1.staging";
const PENDING: &str = ".bcore-save-v1.pending";
const MANIFEST: &str = "manifest";
const MAX_MANIFEST: usize = 8 * 1024 * 1024;
const MAX_COLUMN: usize = 64 * 1024 * 1024;
type Hash = [u8; 32];
type Result<T> = std::result::Result<T, ChunkStoreError>;

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

pub(super) fn sync_dir(path: &Path) -> io::Result<()> {
    // std does not provide a portable Windows directory flush.
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(crate) fn directory(parent: &Path, name: &str, create: bool) -> io::Result<PathBuf> {
    let path = parent.join(name);
    if create {
        match fs::create_dir(&path) {
            Ok(()) => sync_dir(parent)?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    if !path.symlink_metadata()?.is_dir() {
        return Err(invalid("expected a real world subdirectory"));
    }
    Ok(path)
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    if result.is_err() {
        drop(file);
        let _ = fs::remove_file(path);
    }
    result
}

fn read_file(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= limit as u64 => {}
        Ok(_) => return Err(invalid("unexpected save file type or size")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("save file exceeded its size limit"));
    }
    Ok(Some(bytes))
}

// The manifest never supplies a filesystem path. Each kind must have a typed
// decoder and a unique, deterministic path relative to the admitted world.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Target {
    Chunk(i32, i32),
    Drops,
    Player(ProfileKey),
    Settings,
}

impl Target {
    fn path(self, store: &ChunkStore, create: bool) -> io::Result<PathBuf> {
        match self {
            Self::Chunk(x, z) => {
                directory(store.root(), "chunks", create)?;
                Ok(store.chunk_path(x, z))
            }
            Self::Drops => Ok(store.root().join("bcore-items.dat")),
            Self::Player(key) => key.path(store, create),
            Self::Settings => Ok(store.root().join("bcore-game-rules.dat")),
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::Chunk(..) => MAX_COLUMN,
            Self::Drops | Self::Player(_) => crate::nbt::file::MAX_COMPRESSED,
            Self::Settings => 64 * 1024,
        }
    }

    fn validate(self, store: &ChunkStore, seed: i64, bytes: &[u8]) -> Result<()> {
        if bytes.len() > self.limit() {
            return Err(invalid("gameplay save exceeds its file limit").into());
        }
        match self {
            Self::Chunk(x, z) => {
                store.decode_at(x, z, bytes)?;
            }
            Self::Drops => drop(DropSnapshot::decode(bytes, store.version(), seed)?),
            Self::Player(key) => key.validate(store, seed, bytes)?,
            Self::Settings => {
                SettingsSnapshot::decode(bytes, store.version(), seed)?;
            }
        }
        Ok(())
    }
}

impl ChunkStore {
    pub(super) fn load_settings(&self, seed: i64) -> Result<SettingsSnapshot> {
        let path = Target::Settings.path(self, false)?;
        let Some(bytes) = read_file(&path, Target::Settings.limit())? else {
            return Ok(SettingsSnapshot::default());
        };
        Ok(SettingsSnapshot::decode(&bytes, self.version(), seed)?)
    }

    pub(crate) fn load_drops(&self, seed: i64) -> Result<DropSnapshot> {
        let path = Target::Drops.path(self, false)?;
        let Some(bytes) = read_file(&path, Target::Drops.limit())? else {
            return Ok(DropSnapshot::default());
        };
        Ok(DropSnapshot::decode(&bytes, self.version(), seed)?)
    }
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    target: Target,
    before: Option<Hash>,
    after: Hash,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    world: WorldMetadata,
    entries: Vec<Entry>,
}

fn hash(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

impl Manifest {
    fn write(&self, dir: &Path) -> io::Result<()> {
        let mut bytes = Vec::from([0; 32]);
        serde_json::to_writer(&mut bytes, self)?;
        if bytes.len() > MAX_MANIFEST {
            return Err(invalid("save manifest exceeds its size limit"));
        }
        let checksum = hash(&bytes[32..]);
        bytes[..32].copy_from_slice(&checksum);
        write_new(&dir.join(MANIFEST), &bytes)?;
        sync_dir(dir)
    }

    fn read(dir: &Path, world: &WorldMetadata) -> io::Result<Self> {
        let bytes = read_file(&dir.join(MANIFEST), MAX_MANIFEST)?
            .ok_or_else(|| invalid("missing committed save manifest"))?;
        if bytes.len() < 32 || bytes[..32] != hash(&bytes[32..]) {
            return Err(invalid("save manifest checksum mismatch"));
        }
        let manifest: Self = serde_json::from_slice(&bytes[32..])?;
        if &manifest.world != world || manifest.entries.is_empty() {
            return Err(invalid("foreign or empty save manifest"));
        }
        Ok(manifest)
    }
}

fn staged(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!("{index}.new"))
}

/// Only numbered staging files and the manifest belong to this writer. Never
/// recurse into unexpected paths, even for an uncommitted directory.
fn contents(dir: &Path, count: usize) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let index = name
            .to_str()
            .and_then(|s| s.strip_suffix(".new"))
            .and_then(|s| s.parse::<usize>().ok());
        if !entry.file_type()?.is_file()
            || name != MANIFEST
                && !index.is_some_and(|i| i < count && staged(dir, i) == entry.path())
        {
            return Err(invalid("unexpected entry in save journal"));
        }
        files.push(entry.path());
    }
    Ok(files)
}

fn discard_staging(root: &Path) -> io::Result<()> {
    let dir = directory(root, STAGING, false)?;
    for file in contents(&dir, usize::MAX)? {
        fs::remove_file(file)?;
    }
    fs::remove_dir(dir)?;
    sync_dir(root)
}

fn exists(root: &Path, name: &str) -> io::Result<bool> {
    match directory(root, name, false) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn require_clean(store: &ChunkStore) -> io::Result<()> {
    if exists(store.root(), PENDING)? {
        return Err(invalid("committed gameplay save requires recovery"));
    }
    Ok(())
}

/// The lock is held for preparation, publication and cleanup. Direct terrain
/// writers take a shared lock on the same metadata file. No tick lock is held.
pub(crate) struct SaveBatch<'a> {
    store: &'a ChunkStore,
    _lock: File,
    manifest: Manifest,
    staging: Option<PathBuf>,
}

impl<'a> SaveBatch<'a> {
    pub(crate) fn begin(store: &'a ChunkStore, seed: i64) -> Result<Self> {
        let file = store.metadata_file()?;
        file.lock()?;
        let world = store.identity(&file, seed)?;
        recover(store, &world)?;
        Ok(Self {
            store,
            _lock: file,
            manifest: Manifest {
                world,
                entries: Vec::new(),
            },
            staging: None,
        })
    }

    pub(crate) fn chunk(&mut self, x: i32, z: i32, column: &ChunkColumn) -> Result<()> {
        let bytes = self.store.encode_for_save(x, z, column)?;
        self.stage(Target::Chunk(x, z), &bytes)
    }

    pub(crate) fn player(&mut self, key: ProfileKey, bytes: &[u8]) -> Result<()> {
        self.stage(Target::Player(key), bytes)
    }

    pub(crate) fn drops(&mut self, snapshot: &DropSnapshot) -> Result<()> {
        let bytes = snapshot.encode(self.store.version(), self.manifest.world.seed)?;
        self.stage(Target::Drops, &bytes)
    }

    pub(crate) fn settings(&mut self, snapshot: &SettingsSnapshot) -> Result<()> {
        let bytes = snapshot.encode(self.store.version(), self.manifest.world.seed)?;
        self.stage(Target::Settings, &bytes)
    }

    fn stage(&mut self, target: Target, bytes: &[u8]) -> Result<()> {
        let root = self.store.root();
        let seed = self.manifest.world.seed;
        target.validate(self.store, seed, bytes)?;
        let path = target.path(self.store, true)?;
        let before = match read_file(&path, target.limit())? {
            Some(old) => {
                target.validate(self.store, seed, &old)?;
                if old == bytes {
                    return Ok(());
                }
                Some(hash(&old))
            }
            None => None,
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if root.metadata()?.dev() != path.parent().unwrap().metadata()?.dev() {
                return Err(invalid("gameplay save spans multiple filesystems").into());
            }
        }
        let dir = match &self.staging {
            Some(dir) => dir,
            None => {
                let dir = root.join(STAGING);
                fs::create_dir(&dir)?;
                self.staging.insert(dir)
            }
        };
        let index = self.manifest.entries.len();
        write_new(&staged(dir, index), bytes)?;
        #[cfg(test)]
        tests::interrupt("staging");
        self.manifest.entries.push(Entry {
            target,
            before,
            after: hash(bytes),
        });
        Ok(())
    }

    pub(crate) fn commit(mut self) -> Result<()> {
        let Some(dir) = &self.staging else {
            return Ok(());
        };
        self.manifest.write(dir)?;
        if Manifest::read(dir, &self.manifest.world)? != self.manifest {
            return Err(invalid("staged manifest differs from the save batch").into());
        }
        let plan = Plan::check(self.store, dir, &self.manifest, false)?;
        #[cfg(test)]
        tests::interrupt("prepared");
        let root = self.store.root();
        fs::rename(dir, root.join(PENDING))?;
        self.staging = None;
        sync_dir(root)?;
        #[cfg(test)]
        tests::interrupt("committed");
        plan.install(root)
    }
}

impl Drop for SaveBatch<'_> {
    fn drop(&mut self) {
        if self.staging.is_some() {
            if let Err(error) = discard_staging(self.store.root()) {
                eprintln!("[bcore] could not discard uncommitted save: {error}");
            }
        }
    }
}

struct Plan {
    moves: Vec<(usize, PathBuf)>,
    parents: BTreeSet<PathBuf>,
}

impl Plan {
    fn check(store: &ChunkStore, dir: &Path, manifest: &Manifest, replay: bool) -> Result<Self> {
        contents(dir, manifest.entries.len())?;
        let mut plan = Self {
            moves: Vec::new(),
            parents: BTreeSet::new(),
        };
        // Preflight and install in the same order: BCC, items, players, settings.
        let mut targets = BTreeMap::new();
        for (i, entry) in manifest.entries.iter().enumerate() {
            if targets.insert(entry.target, (i, entry)).is_some()
                || entry.before == Some(entry.after)
            {
                return Err(invalid("duplicate or unchanged save target").into());
            }
        }
        for (target, (i, entry)) in targets {
            let path = target.path(store, false)?;
            plan.parents.insert(path.parent().unwrap().to_owned());
            let current = read_file(&path, target.limit())?;
            let old = current.as_deref().map(hash);
            let applied = replay && old == Some(entry.after);
            if !applied && old != entry.before {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} differs from both save revisions", path.display()),
                )
                .into());
            }
            let replacement = read_file(&staged(dir, i), target.limit())?;
            if replacement
                .as_deref()
                .is_some_and(|bytes| hash(bytes) != entry.after)
                || replacement.is_none() && !applied
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("missing or damaged staged file for {}", path.display()),
                )
                .into());
            }
            // Live batches already decoded these exact bytes before staging.
            if replay {
                for bytes in current.iter().chain(&replacement) {
                    target.validate(store, manifest.world.seed, bytes)?;
                }
            }
            if !applied {
                plan.moves.push((i, path));
            }
        }
        Ok(plan)
    }

    fn install(self, root: &Path) -> Result<()> {
        let pending = root.join(PENDING);
        for (i, path) in self.moves {
            fs::rename(staged(&pending, i), path)?;
            #[cfg(test)]
            tests::interrupt(&format!("moved-{i}"));
        }
        for dir in self.parents {
            sync_dir(&dir)?;
        }
        sync_dir(&pending)?;
        // First retire the whole journal. A crash during its cleanup must never
        // look like a committed set with a missing manifest.
        fs::rename(&pending, root.join(STAGING))?;
        sync_dir(root)?;
        #[cfg(test)]
        tests::interrupt("retired");
        discard_staging(root)?;
        Ok(())
    }
}

pub(super) fn recover(store: &ChunkStore, world: &WorldMetadata) -> Result<()> {
    let root = store.root();
    if exists(root, STAGING)? {
        require_clean(store)?;
        discard_staging(root)?;
    } else if exists(root, PENDING)? {
        let dir = root.join(PENDING);
        let manifest = Manifest::read(&dir, world)?;
        Plan::check(store, &dir, &manifest, true)?.install(root)?;
    }
    Ok(())
}
