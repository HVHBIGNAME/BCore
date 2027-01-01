//! Offline identity, login ownership and the hand-off between the connection,
//! gameplay and save threads. Only the gameplay thread retires a live profile.
mod codec;
mod storage;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::{inventory::Inventory, life::Life, PlayerContext};
use crate::shared::{PlayerHandle, PlayerId, ServerState};
use crate::world::PlayerView;

pub(super) use crate::nbt::file::{identity, invalid, Fields, Tags};
pub(super) use codec::{compound_list, doubles, uuid_tag, vector};

/// Java UUIDUtil.createOfflinePlayerUUID. The login-start UUID is echoed on
/// the wire for compatibility, but can never select somebody else's file.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct Key([u8; 16]);

impl Key {
    fn offline(name: &str) -> Self {
        let mut bytes = md5::compute(format!("OfflinePlayer:{name}").as_bytes()).0;
        bytes[6] = (bytes[6] & 0x0f) | 0x30;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Self(bytes)
    }
}

impl PlayerHandle {
    /// Never bind a persisted item to the session UUID supplied in Login Start.
    pub(in crate::blocks) fn offline_uuid(&self) -> [u8; 16] {
        self.first_inventory
            .as_ref()
            .map_or_else(|| Key::offline(&self.name), |first| first.key)
            .0
    }
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, byte) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// No terrain subscriptions, menu IDs, other viewers' slots or pending actions.
#[derive(Debug, Clone, Default)]
struct Snapshot {
    context: PlayerContext,
    inventory: Inventory,
}

impl Snapshot {
    fn capture(player: &PlayerHandle, inventories: &BTreeMap<PlayerId, Inventory>) -> Self {
        let ctx = player.context();
        let inventory = inventories.get(&player.id).unwrap_or_else(|| {
            &player
                .first_inventory
                .as_ref()
                .expect("profile owner")
                .inventory
        });
        let mut context = PlayerContext {
            position: ctx.position,
            rotation: ctx.rotation,
            grounded: ctx.grounded,
            game_mode: ctx.game_mode,
            life: ctx.life.detached(),
            drop_random: ctx.drop_random,
            ..PlayerContext::default()
        };
        context.motion.velocity_y = ctx.motion.velocity_y;
        context.motion.fall = ctx.motion.fall;
        context.motion.rise = ctx.motion.rise;
        Self {
            context,
            inventory: inventory.detached(),
        }
    }
}

/// The immutable first menu is available even when the player disconnects
/// between play login and the first queued action.
#[derive(Debug)]
pub(crate) struct FirstInventory {
    key: Key,
    inventory: Inventory,
}

impl FirstInventory {
    pub(super) fn adopt(&self) -> Inventory {
        self.inventory.clone()
    }

    pub(crate) fn join_frames(&self, life: &Life, out: &mut Vec<u8>, show_death: bool) {
        life.join_frames(out, self.inventory.selected, show_death);
        out.extend(crate::gameplay::encode_game_state_change(13, 0.));
        out.extend(self.inventory.content());
    }
}

#[derive(Debug)]
enum Owner {
    Connecting,
    Playing(PlayerHandle),
    Leaving(PlayerHandle),
}

#[derive(Debug, Default)]
struct Profiles {
    owners: BTreeMap<Key, Owner>,
    // A fast reconnect reads the last tick snapshot while the old write is
    // queued or in flight. Completion only releases the exact Arc it wrote.
    pending: BTreeMap<Key, Arc<Snapshot>>,
}

#[derive(Debug, Default)]
pub(crate) struct Reservations {
    profiles: Mutex<Profiles>,
    retired: Condvar,
}

pub(crate) struct Login<'a> {
    server: &'a ServerState,
    name: &'a str,
    key: Key,
    saved: Option<Arc<Snapshot>>,
    connecting: bool,
}

impl Drop for Login<'_> {
    fn drop(&mut self) {
        if self.connecting {
            let mut profiles = self.server.profiles.profiles.lock().expect("profiles");
            profiles.owners.remove(&self.key);
        }
    }
}

impl<'a> Login<'a> {
    pub(crate) fn reserve(server: &'a ServerState, name: &'a str) -> io::Result<Self> {
        let key = Key::offline(name);
        let reservations = &server.profiles;
        let mut profiles = reservations.profiles.lock().expect("profiles");
        if matches!(profiles.owners.get(&key), Some(Owner::Leaving(_))) {
            // Wait on the connection thread only, never for file I/O. This
            // covers /list already showing the old connection as offline.
            (profiles, _) = reservations
                .retired
                .wait_timeout_while(profiles, Duration::from_secs(2), |p| {
                    matches!(p.owners.get(&key), Some(Owner::Leaving(_)))
                })
                .expect("profile retirement");
        }
        if profiles.owners.contains_key(&key) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "profile already connected",
            ));
        }
        profiles.owners.insert(key, Owner::Connecting);
        let mut login = Self {
            server,
            name,
            key,
            saved: profiles.pending.get(&key).cloned(),
            connecting: true,
        };
        drop(profiles);
        if login.saved.is_none() {
            if let Some(store) = server.world().store() {
                login.saved = storage::read(store, server.world().seed(), key)?.map(Arc::new);
            }
        }
        Ok(login)
    }

    /// Resolve the world's spawn independently of the saved position. In
    /// particular a player who left underground must stay underground.
    pub(crate) fn view(&self, x: i32, z: i32) -> io::Result<PlayerView> {
        let spawn = self
            .server
            .world()
            .try_land_spawn(x, z)
            .map_err(io::Error::other)?;
        let [x, y, z] = self
            .saved
            .as_ref()
            .map_or(spawn.into(), |saved| saved.context.position);
        let mut view = PlayerView::new(x, y, z).with_view_distance(self.server.view_distance());
        view.spawn = spawn;
        if let Some(saved) = &self.saved {
            view.follow(&saved.context);
        }
        view.expect_teleport(1);
        Ok(view)
    }

    pub(crate) fn velocity_y(&self) -> f64 {
        self.saved
            .as_ref()
            .map_or(0., |saved| saved.context.motion.velocity_y)
    }

    pub(crate) fn register(mut self, uuid: [u8; 16], view: &PlayerView) -> PlayerHandle {
        let snapshot = self
            .saved
            .take()
            .map(Arc::unwrap_or_clone)
            .unwrap_or_default();
        let first = FirstInventory {
            key: self.key,
            inventory: snapshot.inventory,
        };
        let handle = self
            .server
            .join_profile(self.name, uuid, snapshot.context, first, view);
        self.connecting = false;
        handle
    }
}

#[derive(Default)]
pub(super) struct SaveProfiles(BTreeMap<Key, Arc<Snapshot>>);

impl SaveProfiles {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Reservations {
    // Both transitions are made under the registry's write lock. No method
    // holding the profile lock may call back into the player registry.
    pub(crate) fn activate(&self, handle: &PlayerHandle) {
        let key = handle.first_inventory.as_ref().expect("profile").key;
        let mut profiles = self.profiles.lock().expect("profiles");
        let owner = profiles.owners.get_mut(&key).expect("reserved profile");
        assert!(matches!(owner, Owner::Connecting));
        *owner = Owner::Playing(handle.clone());
    }

    pub(crate) fn leave(&self, handle: PlayerHandle) {
        if let Some(first) = &handle.first_inventory {
            let mut profiles = self.profiles.lock().expect("profiles");
            profiles.owners.insert(first.key, Owner::Leaving(handle));
        }
    }

    pub(super) fn retire(&self, inventories: &BTreeMap<PlayerId, Inventory>) -> Vec<PlayerId> {
        let mut profiles = self.profiles.lock().expect("profiles");
        let Profiles { owners, pending } = &mut *profiles;
        let mut retired = Vec::new();
        owners.retain(|&key, owner| {
            if let Owner::Leaving(player) = owner {
                let saved = Snapshot::capture(player, inventories);
                pending.insert(key, Arc::new(saved));
                retired.push(player.id);
                false
            } else {
                true
            }
        });
        if !retired.is_empty() {
            self.retired.notify_all();
        }
        retired
    }

    pub(super) fn batch(
        &self,
        inventories: &BTreeMap<PlayerId, Inventory>,
        changed: &BTreeSet<PlayerId>,
        all: bool,
    ) -> SaveProfiles {
        let mut profiles = self.profiles.lock().expect("profiles");
        let Profiles { owners, pending } = &mut *profiles;
        if all || !changed.is_empty() {
            for (&key, owner) in owners.iter() {
                let player = match owner {
                    Owner::Connecting => continue,
                    Owner::Playing(p) | Owner::Leaving(p) => p,
                };
                if all || changed.contains(&player.id) {
                    pending.insert(key, Arc::new(Snapshot::capture(player, inventories)));
                }
            }
        }
        SaveProfiles(pending.clone())
    }

    pub(super) fn saved(&self, written: &SaveProfiles) {
        let mut profiles = self.profiles.lock().expect("profiles");
        for (key, snapshot) in &written.0 {
            if profiles
                .pending
                .get(key)
                .is_some_and(|p| Arc::ptr_eq(p, snapshot))
            {
                profiles.pending.remove(key);
            }
        }
    }
}
