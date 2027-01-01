# Read-only dashboard and control API

Start BCore and open **http://127.0.0.1:25575/** on the same computer. The
console prints the bound address, including the assigned port if you pass `0`.
The executable contains the HTML, CSS, JavaScript and SVG artwork. The browser
requests data from that server only. GitHub Pages hosts [instructions](https://hvhbigname.github.io/BCore/admin.html)
and the public project tracker. It never requests the local roster.

[Desktop screenshot](../site/assets/dashboard-desktop.png) ·
[Mobile screenshot](../site/assets/dashboard-mobile.png)

```powershell
cargo run -p bcore --release --locked -- --control-host 127.0.0.1 --control-port 25575
```

The game port defaults to `25565`. The HTTP port is separate. To use a phone
on a trusted LAN, bind `--control-host` to the server's LAN address, then open
that address and the control port on the phone. Anyone with access to the port
can see the player names. There is no authentication, TLS, write endpoint or
cross-origin permission. Do not expose the control port to the internet.

| Endpoint | Response |
| --- | --- |
| `GET /` or `/admin.html` | Dashboard in Russian; `/admin.css` and `/admin.js` are the two assets |
| `GET /runtime` | Current state, sorted roster, chunk counters and up to 60 completed tick windows |
| `GET /health` | Runtime status, Minecraft version and protocol |
| `GET /metrics` | Online players, view distance and shutdown state |
| `GET /players` | Current player names |

Other paths return `404`; methods other than `GET` return `405` with `Allow: GET`.
The HTTP/1 listener uses four workers and one request per connection. It accepts
fragmented headers, up to 8 KiB and 64 fields, with a three-second read deadline.
Malformed requests return `400`, timeouts `408`, and oversized headers `431`.
On loopback use `localhost` or the bound IP in `Host`. Responses disable caching.

## Reading `/runtime`

The dashboard starts with a fresh request, then waits five seconds after each
response before the next one. It skips automatic requests in hidden tabs. Use
**Авто** to pause or resume and **Обновить** to refresh on demand. A failed
request leaves the last successful values on screen with a warning. Restarting
BCore on the same address replaces the whole history on the next refresh.

| Field | Meaning |
| --- | --- |
| `status` | `starting` before the first tick, `running` during play, `stalled` after 2.5 s without a completed tick, `stopping` for shutdown |
| `minecraft`, `protocol`, `data_version` | Identity of the admitted world, including the legacy path |
| `players`, `max_players` | Sorted array of names and the capacity announced by the game protocol |
| `view_distance`, `difficulty`, `day_time` | Radius in chunks, difficulty ID 0–3, Overworld ticks modulo 24,000 (0 = 06:00) |
| `chunks.cached`, `chunks.pending` | Encoded chunk payloads in memory and reserved generation jobs including running work. These counters exclude unreserved view requests. |
| `ticks.uptime_ms`, `ticks.total_ticks`, `ticks.last_tick_age_ms` | Elapsed time since the tick loop started, completed ticks, and time since the latest one. Elapsed times are `null` until available. |
| `ticks.history` | Oldest to newest. Each entry has `end_ms` since loop start, `elapsed_ms`, `ticks`, `tps`, `avg_gameplay_ms` and `max_gameplay_ms`. |

Each window closes at the first completed tick after at least five seconds.
TPS uses the measured duration, including delays. Gameplay time covers
`BlockOwner::tick`, excluding clock broadcast, sleep and work on other threads.
The console uses the same report, rounded to one decimal for TPS and two for
the peak in milliseconds. History starts empty. The graph leaves unmeasured
time blank. The server collects counters independently; the roster and the
displayed count always come from the same list.

## Browser check

The [Playwright check](../scripts/migration-26.3/check_dashboard.py) requires
Python 3.11+, the `playwright` package and Chromium. It starts two processes
per release in new test directories, reuses the HTTP port after shutdown,
and keeps logs, screenshots and `results.json` under a new `target/` directory.
Use a fresh output path for every run. Omit `--chromium` for Playwright's
installed Chromium. The probe uses two offline TCP players at view distance 1.

The [recorded check](metrics/dashboard-26_3.json) covers eight widths from
320 to 1,366 px, touch controls, loss of connectivity and restart. Each server
reported 100 ticks in the first completed window. The release workspace tests
were running at the same time, so the timings only verify the display.

```sh
cargo build --release --locked -p bcore
python -B scripts/run_generation_check.py dashboard -- python -B scripts/migration-26.3/check_dashboard.py --binary target/release/bcore --chromium /usr/bin/chromium --output target/dashboard-check
```

## Rust / C ABI boundary (`bcore-ffi`)

The three original JSON endpoints are also exposed without HTTP by the
`crates/bcore-ffi` crate (`cdylib`, `staticlib` and `rlib`) for embedded shells
and mobile integration. The HTTP and FFI paths share
`bcore_protocol::control::{health_json,metrics_json,players_json,response_for}`.
The live `/runtime` response and dashboard assets are HTTP-only. In-memory
handles do not start any worker or listener.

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

## Android JNI wrapper and APK shell

`crates/bcore-jni` (`libbcore_jni.so`) wraps the read-only `bcore-ffi` boundary
for the Java class `dev.bcore.app.NativeStatus`. Thirteen JNI symbols map
`createServer`/`createServerWithViewDistance`/`destroyServer`, the three JSON
responses (`healthJson`, `metricsJson`, `playersJson`), default responses,
`responseJson`, `abiVersion`, `serverProtocol` and `serverDataVersion`; there
are no gameplay or world-write methods.

The `android/` Gradle project (AGP 8.13.2, compileSdk 36, minSdk 28, Java 17)
contains a plain `Activity` status panel and no AndroidX/Compose dependency.
`scripts/build-android-jni.py` builds and stages the native library for an ABI.

Verified 31 December 2026, local SDK 36 + NDK 30.0.14904198. See the
[build and JVM test commands](../android/README.md).

- `python scripts/build-android-jni.py --target x86_64-linux-android` and
  `--target aarch64-linux-android` -> **EXIT=0**:
  - x86_64 ELF `libbcore_jni.so` 9,492,192 bytes;
  - arm64-v8a ELF `libbcore_jni.so` 9,572,712 bytes;
  - `llvm-nm -D` lists all 13 `Java_dev_bcore_app_NativeStatus_*` entries.
- `gradle -p android assembleDebug --offline --no-daemon` -> **BUILD SUCCESSFUL**:
  - `app-debug.apk` 19,096,424 bytes, debug v2 signature verified; `zipalign -c -P 16` passed;
  - `aapt2 dump badging`: package `dev.bcore.app`, launchable
    `dev.bcore.app.MainActivity`, `minSdkVersion 28`, `targetSdkVersion 36`,
    `native-code: 'arm64-v8a' 'x86_64'`;
  - APK contains `classes.dex`, `classes2.dex`, `AndroidManifest.xml`,
    `lib/arm64-v8a/libbcore_jni.so` and `lib/x86_64/libbcore_jni.so`;
  - `dexdump` confirms `Ldev/bcore/app/MainActivity;` and
    `Ldev/bcore/app/NativeStatus;` in the APK dex.
- Linux JVM `-ea -Xcheck:jni`: `NativeStatus: 13 JNI methods OK`. The static
  FFI snapshot and the default handle both use view distance 8.
- Android 13 (API 33) x86_64 emulator: cold start and Refresh displayed ABI 1,
  protocol 777, data 5023 and the three expected JSON objects. ARM64 device
  execution, release signing and store packaging remain unverified. The app
  displays a local snapshot only. It does not run the TCP server.
