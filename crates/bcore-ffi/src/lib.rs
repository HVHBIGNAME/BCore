// Rust 2024+ requires `#[unsafe(no_mangle)]` on exported symbols even though
// this crate contains no unsafe blocks or raw-pointer dereferences; the
// existing core/protocol/registry/worldgen crates keep `#![forbid(unsafe_code)]`.
//! Verified safe Rust and C ABI boundary for BCore's read-only status/health API.
//!
//! The C ABI intentionally exposes no raw-pointer arguments: callers identify
//! in-memory server snapshots by integer handles, and JSON results are returned
//! as NUL-terminated strings owned by the FFI cache. Returned pointers remain
//! valid until the next response request for the same handle or until
//! [`bcore_ffi_server_destroy`] is called. The boundary is read-only (players
//! cannot be joined, kicked or mutated through it).

use std::collections::BTreeMap;
use std::ffi::CString;
use std::os::raw::c_char;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bcore_protocol::chunk_store::ChunkStoreVersion;
use bcore_protocol::control;
use bcore_protocol::shared::{ServerState, SharedServer};
use bcore_protocol::world_state::{World, DEFAULT_SEED};

pub const ABI_VERSION: u32 = 1;
pub const DEFAULT_VIEW_DISTANCE: i32 = 8;

/// Build an isolated in-memory 26.3 server snapshot for status/health checks.
pub fn in_memory_server_26_3(view_distance: i32) -> SharedServer {
    let state = ServerState::with_world(World::in_memory_version(
        DEFAULT_SEED,
        ChunkStoreVersion::V26_3,
    ))
    .with_view_distance(view_distance);
    Arc::new(state)
}

/// Safe Rust view over the same read-only JSON contract as the HTTP control API.
#[derive(Debug)]
pub struct StatusServer {
    server: SharedServer,
}

impl StatusServer {
    pub fn in_memory_26_3() -> Self {
        Self::with_view_distance(DEFAULT_VIEW_DISTANCE)
    }

    pub fn with_view_distance(view_distance: i32) -> Self {
        Self {
            server: in_memory_server_26_3(view_distance),
        }
    }

    pub fn health_json(&self) -> String {
        control::health_json(&self.server)
    }

    pub fn metrics_json(&self) -> String {
        control::metrics_json(&self.server)
    }

    pub fn players_json(&self) -> String {
        control::players_json(&self.server)
    }

    pub fn protocol_id(&self) -> i32 {
        self.server.world().version().protocol_version()
    }

    pub fn data_version(&self) -> i32 {
        self.server.world().version().data_version()
    }
}

#[derive(Default)]
struct HandleRegistry {
    servers: BTreeMap<u64, SharedServer>,
    responses: BTreeMap<(u64, &'static str), CString>,
}

fn registry() -> &'static Mutex<HandleRegistry> {
    static REGISTRY: OnceLock<Mutex<HandleRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HandleRegistry::default()))
}

fn next_handle() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

struct DefaultBodies {
    health: CString,
    metrics: CString,
    players: CString,
}

fn default_bodies() -> &'static DefaultBodies {
    static BODIES: OnceLock<DefaultBodies> = OnceLock::new();
    BODIES.get_or_init(|| {
        let server = in_memory_server_26_3(DEFAULT_VIEW_DISTANCE);
        let cstr = |value: String| CString::new(value).expect("control JSON has no NUL bytes");
        DefaultBodies {
            health: cstr(control::health_json(&server)),
            metrics: cstr(control::metrics_json(&server)),
            players: cstr(control::players_json(&server)),
        }
    })
}

fn response_path(path: &'static str) -> fn(&SharedServer) -> String {
    match path {
        "/health" => control::health_json,
        "/metrics" => control::metrics_json,
        "/players" => control::players_json,
        _ => unreachable!("internal read-only path"),
    }
}

fn cached_response(handle: u64, path: &'static str) -> *const c_char {
    let Ok(mut reg) = registry().lock() else {
        return ptr::null();
    };
    let Some(server) = reg.servers.get(&handle).cloned() else {
        return ptr::null();
    };
    let body = response_path(path)(&server);
    let Ok(value) = CString::new(body) else {
        return ptr::null();
    };
    reg.responses.insert((handle, path), value);
    reg.responses
        .get(&(handle, path))
        .map_or(ptr::null(), |value| value.as_ptr())
}

fn register_server(view_distance: i32) -> u64 {
    let handle = next_handle();
    let server = in_memory_server_26_3(view_distance);
    let Ok(mut reg) = registry().lock() else {
        return 0;
    };
    reg.servers.insert(handle, server);
    handle
}

/// Default isolated in-memory 26.3 snapshot rendered from the C ABI cache.
pub fn default_health_json() -> String {
    default_bodies().health.to_string_lossy().into_owned()
}

pub fn default_metrics_json() -> String {
    default_bodies().metrics.to_string_lossy().into_owned()
}

pub fn default_players_json() -> String {
    default_bodies().players.to_string_lossy().into_owned()
}

/// Safe helper used by Rust callers/tests to read a cached response by handle.
pub fn server_response_json(handle: u64, path: &str) -> Option<String> {
    let path = match path {
        "/health" => "/health",
        "/metrics" => "/metrics",
        "/players" => "/players",
        _ => return None,
    };
    let reg = registry().lock().ok()?;
    let server = reg.servers.get(&handle)?.clone();
    Some(response_path(path)(&server))
}

pub fn server_player_count(handle: u64) -> Option<usize> {
    let reg = registry().lock().ok()?;
    Some(reg.servers.get(&handle)?.player_count())
}

pub fn server_view_distance(handle: u64) -> Option<i32> {
    let reg = registry().lock().ok()?;
    Some(reg.servers.get(&handle)?.view_distance())
}

pub fn server_version(handle: u64) -> Option<ChunkStoreVersion> {
    let reg = registry().lock().ok()?;
    Some(reg.servers.get(&handle)?.world().version())
}

// ---------------------------------------------------------------------------
// C ABI
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_health_json() -> *const c_char {
    default_bodies().health.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_metrics_json() -> *const c_char {
    default_bodies().metrics.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_players_json() -> *const c_char {
    default_bodies().players.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_create() -> u64 {
    register_server(DEFAULT_VIEW_DISTANCE)
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_create_with_view_distance(view_distance: i32) -> u64 {
    register_server(view_distance)
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_destroy(handle: u64) -> i32 {
    let Ok(mut reg) = registry().lock() else {
        return 0;
    };
    let removed = reg.servers.remove(&handle).is_some();
    reg.responses.retain(|(owner, _), _| *owner != handle);
    i32::from(removed)
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_health_json(handle: u64) -> *const c_char {
    cached_response(handle, "/health")
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_metrics_json(handle: u64) -> *const c_char {
    cached_response(handle, "/metrics")
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_players_json(handle: u64) -> *const c_char {
    cached_response(handle, "/players")
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_player_count(handle: u64) -> i32 {
    server_player_count(handle).map_or(-1, |value| value as i32)
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_view_distance(handle: u64) -> i32 {
    server_view_distance(handle).unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_protocol(handle: u64) -> i32 {
    server_version(handle).map_or(-1, |version| version.protocol_version())
}

#[unsafe(no_mangle)]
pub extern "C" fn bcore_ffi_server_data_version(handle: u64) -> i32 {
    server_version(handle).map_or(-1, |version| version.data_version())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_status_api_matches_the_read_only_http_contract() {
        let server = StatusServer::in_memory_26_3();
        assert_eq!(server.protocol_id(), 777);
        assert_eq!(server.data_version(), 5023);
        let health = server.health_json();
        assert_eq!(
            health,
            r#"{"status":"ok","minecraft":"26.3","protocol":777}"#
        );
        let metrics: serde_json::Value = serde_json::from_str(&server.metrics_json()).unwrap();
        assert_eq!(metrics["players"], 0);
        assert_eq!(metrics["view_distance"], DEFAULT_VIEW_DISTANCE);
        assert_eq!(metrics["shutting_down"], false);
        assert_eq!(server.players_json(), r#"{"players":[]}"#);
    }

    #[test]
    fn c_abi_handles_are_read_only_and_cached() {
        assert_eq!(bcore_ffi_abi_version(), ABI_VERSION);
        assert!(!bcore_ffi_health_json().is_null());
        assert!(!bcore_ffi_metrics_json().is_null());
        assert!(!bcore_ffi_players_json().is_null());

        let handle = bcore_ffi_server_create();
        assert_ne!(handle, 0);
        assert_eq!(bcore_ffi_server_protocol(handle), 777);
        assert_eq!(bcore_ffi_server_data_version(handle), 5023);
        assert_eq!(bcore_ffi_server_player_count(handle), 0);
        assert_eq!(
            bcore_ffi_server_view_distance(handle),
            DEFAULT_VIEW_DISTANCE
        );
        assert!(!bcore_ffi_server_health_json(handle).is_null());
        assert!(!bcore_ffi_server_metrics_json(handle).is_null());
        assert_eq!(
            server_response_json(handle, "/metrics").unwrap(),
            default_metrics_json()
        );
        assert!(!bcore_ffi_server_players_json(handle).is_null());
        assert_eq!(
            server_response_json(handle, "/health").as_deref(),
            Some(r#"{"status":"ok","minecraft":"26.3","protocol":777}"#)
        );
        assert_eq!(
            server_response_json(handle, "/players").as_deref(),
            Some(r#"{"players":[]}"#)
        );

        let custom = bcore_ffi_server_create_with_view_distance(3);
        assert_ne!(custom, 0);
        assert_eq!(bcore_ffi_server_view_distance(custom), 3);
        let metrics = server_response_json(custom, "/metrics").unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&metrics).unwrap();
        assert_eq!(parsed["view_distance"], 3);
        assert_eq!(bcore_ffi_server_destroy(custom), 1);
        assert_eq!(bcore_ffi_server_destroy(custom), 0);
        assert_eq!(bcore_ffi_server_protocol(custom), -1);
        assert!(bcore_ffi_server_health_json(custom).is_null());
        assert!(server_response_json(handle, "/unknown").is_none());

        assert_eq!(bcore_ffi_server_destroy(handle), 1);
    }
}
