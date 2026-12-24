# Read-only control API

BCore exposes an optional read-only HTTP API for local dashboards and future
mobile clients. It does not execute commands, mutate worlds, or replace the
Minecraft Java protocol.

```powershell
cargo run -p bcore --release -- --control-host 0.0.0.0 --control-port 25575
```

The default bind is `127.0.0.1:25575`. Use an explicit LAN bind only on a
trusted network. There is currently no authentication, TLS, or write endpoint.

| Endpoint | Response |
| --- | --- |
| `GET /health` | Runtime status, Minecraft version and protocol |
| `GET /metrics` | Online players, view distance and shutdown state |
| `GET /players` | Current player names |

All other paths return `404`. Non-GET requests return `405`. The API is a
read-only alpha contract and must gain authentication before internet exposure.


## Rust / C ABI boundary (`bcore-ffi`)

The same read-only JSON contract is exposed without HTTP by the
`crates/bcore-ffi` crate (`cdylib`, `staticlib` and `rlib`) for embedded shells
and mobile integration. The HTTP and FFI paths share
`bcore_protocol::control::{health_json,metrics_json,players_json,response_for}`.

Safe Rust surface:

```rust
let status = bcore_ffi::StatusServer::in_memory_26_3();
assert_eq!(status.health_json(), r#"{"status":"ok","minecraft":"26.3","protocol":777}"#);
```

C header: `crates/bcore-ffi/include/bcore_ffi.h`.

- `bcore_ffi_abi_version()` -> `1`.
- `bcore_ffi_health_json()` / `bcore_ffi_metrics_json()` /
  `bcore_ffi_players_json()` return static JSON for an isolated 26.3 in-memory
  snapshot.
- `bcore_ffi_server_create()` and
  `bcore_ffi_server_create_with_view_distance(d)` return an integer handle (0 on
  failure); `bcore_ffi_server_destroy(handle)` releases it.
- `bcore_ffi_server_health_json(handle)`, `bcore_ffi_server_metrics_json(handle)`
  and `bcore_ffi_server_players_json(handle)` return NUL-terminated JSON matching
  HTTP `GET /health`, `/metrics`, `/players`; NULL for unknown handles.
- Scalar getters: `bcore_ffi_server_player_count`, `bcore_ffi_server_view_distance`,
  `bcore_ffi_server_protocol` (777), `bcore_ffi_server_data_version` (5023).

Returned response pointers remain valid until the next response request for
the same handle or until destroy. There are no raw-pointer input parameters and
no write endpoints; the FFI cannot join, kick, chat or mutate a server. The
existing `bcore-core`, `bcore-protocol`, `bcore-registry` and `bcore-worldgen`
crates keep `#![forbid(unsafe_code)]`; the FFI crate contains no unsafe blocks
or pointer dereferences (only the Rust 2024 `#[unsafe(no_mangle)]` export
attributes).

Android / cross-compilation smoke checks (24 December 2026):

- InstaBox `bcore-tests`: `cargo +nightly-2026-08-21 check -p bcore-ffi
  --target x86_64-linux-android --release --locked -j 2` -> **EXIT=0**;
- local NDK 30.0.14904198:
  `cargo +nightly-2026-08-21 build -p bcore-ffi --target x86_64-linux-android
  --release --locked -j 2` -> **EXIT=0**, producing `libbcore_ffi.so`
  (ELF x86_64, 9.45 MB) and `libbcore_ffi.a` (162 MB); `llvm-nm -D` confirms
  all 14 `bcore_ffi_*` symbols are exported;
- host Linux cdylib C smoke test (compiled against `bcore_ffi.h`) prints
  `abi=1 health={"status":"ok","minecraft":"26.3","protocol":777}`,
  `metrics={"players":0,"view_distance":8,"shutting_down":false}`,
  `players={"players":[]}` and `protocol=777 data=5023 count=0`.

This is a verified library/FFI boundary and cross-compile smoke build, not a
packaged Android application or APK; mobile UI packaging and JNI integration
remain open.
