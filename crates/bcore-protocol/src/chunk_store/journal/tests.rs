use super::*;
use crate::chunk::block_state;
use crate::chunk_store::{encode_chunk_version, ChunkStoreVersion};
use crate::world_state::World;
use std::sync::atomic::{AtomicU64, Ordering};

/// Only the test executable has interruption points. Exiting the child skips
/// Rust destructors on both the save and gameplay threads.
pub(super) fn interrupt(point: &str) {
    if std::env::var("BCORE_TEST_SAVE_CUT").as_deref() == Ok(point) {
        std::process::exit(86);
    }
}

const SEED: i64 = -42;

struct Scratch(ChunkStore);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let parent = std::env::temp_dir().join("opencode");
        fs::create_dir_all(&parent).unwrap();
        let path = parent.join(format!(
            "bcore-journal-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let store = ChunkStore::at_26_3(path);
        store.prepare_world(SEED).unwrap();
        store.save(-1, 0, &ChunkColumn::flat()).unwrap();
        Self(store)
    }

    fn pending(&self) -> PathBuf {
        let mut save = SaveBatch::begin(&self.0, SEED).unwrap();
        for x in [-1, 0] {
            save.chunk(x, 0, &changed()).unwrap();
        }
        let dir = save.staging.take().unwrap();
        save.manifest.write(&dir).unwrap();
        let pending = self.0.root().join(PENDING);
        fs::rename(dir, &pending).unwrap();
        pending
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.root()).unwrap();
    }
}

fn changed() -> ChunkColumn {
    let mut column = ChunkColumn::flat();
    assert!(column.set(3, 79, 1, block_state::DIAMOND_ORE));
    column
}

fn alter_manifest(dir: &Path, f: impl FnOnce(&mut Manifest)) {
    let path = dir.join(MANIFEST);
    let mut manifest: Manifest = serde_json::from_slice(&fs::read(&path).unwrap()[32..]).unwrap();
    f(&mut manifest);
    fs::remove_file(path).unwrap();
    manifest.write(dir).unwrap();
}

#[test]
fn preflight_refuses_damaged_foreign_or_unexpected_journals_before_any_replacement() {
    for fault in [
        "manifest",
        "truncated",
        "metadata",
        "seed",
        "target",
        "duplicate",
        "missing",
        "corrupt",
        "wrong_coords",
        "foreign_version",
        "extra",
        "second_dir",
        "other_column",
    ] {
        let world = Scratch::new();
        let store = &world.0;
        let before = fs::read(store.chunk_path(-1, 0)).unwrap();
        let pending = world.pending();
        let last = staged(&pending, 1);
        match fault {
            "manifest" => fs::remove_file(pending.join(MANIFEST)).unwrap(),
            "truncated" => fs::write(pending.join(MANIFEST), b"broken").unwrap(),
            "metadata" => alter_manifest(&pending, |m| m.world.registry_fingerprint[0] ^= 1),
            "seed" => alter_manifest(&pending, |m| m.world.seed += 1),
            "target" => alter_manifest(&pending, |m| m.entries[1].target = Target::Chunk(1, 0)),
            "duplicate" => alter_manifest(&pending, |m| m.entries[1].target = m.entries[0].target),
            "missing" => fs::remove_file(&last).unwrap(),
            "corrupt" => fs::write(&last, b"truncated").unwrap(),
            "wrong_coords" | "foreign_version" => {
                let (x, v) = if fault == "wrong_coords" {
                    (16, store.version())
                } else {
                    (0, ChunkStoreVersion::V26_2)
                };
                let bytes = encode_chunk_version(x, 0, &changed(), v).unwrap();
                fs::write(&last, &bytes).unwrap();
                alter_manifest(&pending, |m| m.entries[1].after = hash(&bytes));
            }
            "extra" => fs::write(pending.join("notes"), b"untouched").unwrap(),
            "second_dir" => fs::create_dir(store.root().join(STAGING)).unwrap(),
            "other_column" => fs::write(store.chunk_path(19, 8), b"broken").unwrap(),
            _ => unreachable!(),
        }
        assert!(World::open(SEED, store.clone()).is_err(), "{fault}");
        assert!(pending.exists());
        assert_eq!(
            fs::read(store.chunk_path(-1, 0)).unwrap(),
            before,
            "{fault}"
        );
        assert!(!store.contains(0, 0));
        assert!(staged(&pending, 0).is_file());
    }
}

#[test]
fn newer_valid_data_and_missing_prior_files_block_replay_until_the_original_is_restored() {
    for x in [-1, 0] {
        let world = Scratch::new();
        let store = &world.0;
        let before = fs::read(store.chunk_path(-1, 0)).unwrap();
        let pending = world.pending();
        assert!(store.save(1, 2, &changed()).is_err());
        assert!(!store.contains(1, 2));
        assert!(store.prepare_world(SEED + 1).is_err());
        assert!(ChunkStore::at(store.root()).prepare_world(SEED).is_err());
        let path = store.chunk_path(x, 0);
        if x == -1 {
            fs::remove_file(&path).unwrap();
        } else {
            fs::write(
                &path,
                encode_chunk_version(x, 0, &ChunkColumn::flat(), store.version()).unwrap(),
            )
            .unwrap();
        }
        assert!(store.prepare_world(SEED).is_err());
        assert!(SaveBatch::begin(store, SEED).is_err());
        assert!(staged(&pending, 0).is_file());
        if x == -1 {
            assert!(!path.exists());
            fs::write(&path, &before).unwrap();
        } else {
            assert_eq!(fs::read(store.chunk_path(-1, 0)).unwrap(), before);
            assert_eq!(store.load(x, 0).unwrap().unwrap(), ChunkColumn::flat());
            fs::remove_file(&path).unwrap();
        }
        store.prepare_world(SEED).unwrap();
        for x in [-1, 0] {
            assert_eq!(store.load(x, 0).unwrap().unwrap(), changed());
        }
        assert!(!pending.exists());
    }
}

#[test]
fn stale_second_chunk_during_staging_cancels_every_write_and_releases_the_lock() {
    let world = Scratch::new();
    let store = &world.0;
    let mut save = SaveBatch::begin(store, SEED).unwrap();
    let lock = store.metadata_file().unwrap();
    assert!(lock.try_lock_shared().is_err());
    for x in [-1, 0] {
        save.chunk(x, 0, &changed()).unwrap();
    }
    fs::write(store.chunk_path(0, 0), b"changed while staging").unwrap();
    assert!(save.commit().is_err());
    lock.try_lock_shared().unwrap();
    assert_eq!(store.load(-1, 0).unwrap().unwrap(), ChunkColumn::flat());
    assert_eq!(
        fs::read(store.chunk_path(0, 0)).unwrap(),
        b"changed while staging"
    );
    for name in [STAGING, PENDING] {
        assert!(!store.root().join(name).exists());
    }
}

#[test]
fn retry_completes_a_partially_installed_batch_before_a_newer_save() {
    let world = Scratch::new();
    let store = &world.0;
    let pending = world.pending();
    fs::rename(staged(&pending, 0), store.chunk_path(-1, 0)).unwrap();
    let mut next = SaveBatch::begin(store, SEED).unwrap();
    assert!(!pending.exists());
    assert_eq!(store.load(0, 0).unwrap(), Some(changed()));
    next.chunk(0, 0, &ChunkColumn::flat()).unwrap();
    next.commit().unwrap();
    store.prepare_world(SEED).unwrap();
    assert_eq!(store.load(-1, 0).unwrap(), Some(changed()));
    assert_eq!(store.load(0, 0).unwrap(), Some(ChunkColumn::flat()));
}

#[cfg(unix)]
#[test]
fn journal_and_chunk_paths_refuse_symbolic_links_and_unrelated_staging_entries() {
    use std::os::unix::fs::symlink;
    let world = Scratch::new();
    let store = &world.0;
    let original = fs::read(store.chunk_path(-1, 0)).unwrap();
    let marker = store.root().join("marker");
    fs::write(&marker, &original).unwrap();
    let temp = store.root().join(STAGING);
    symlink(store.root(), &temp).unwrap();
    assert!(store.prepare_world(SEED).is_err());
    fs::remove_file(&temp).unwrap();
    fs::create_dir(&temp).unwrap();
    fs::write(temp.join("0.new"), b"partial").unwrap();
    fs::write(temp.join("other"), b"keep").unwrap();
    assert!(store.prepare_world(SEED).is_err());
    assert_eq!(fs::read(temp.join("0.new")).unwrap(), b"partial");
    assert_eq!(fs::read(temp.join("other")).unwrap(), b"keep");
    fs::remove_file(temp.join("other")).unwrap();
    store.prepare_world(SEED).unwrap();
    let dir = world.pending();
    fs::remove_file(staged(&dir, 1)).unwrap();
    symlink(&marker, staged(&dir, 1)).unwrap();
    assert!(store.prepare_world(SEED).is_err());
    assert_eq!(fs::read(store.chunk_path(-1, 0)).unwrap(), original);
    fs::remove_file(store.chunk_path(-1, 0)).unwrap();
    symlink(&marker, store.chunk_path(-1, 0)).unwrap();
    assert!(store.load(-1, 0).is_err());
    assert!(store.prepare_world(SEED).is_err());
    assert_eq!(fs::read(&marker).unwrap(), original);
}
