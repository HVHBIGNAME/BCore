# BCore Status Android shell

Minimal read-only Android UI over the native `bcore-jni` / `bcore-ffi` boundary.
The UI is a plain Java `Activity` (no AndroidX/Compose dependencies): it creates
an in-memory 26.3 status handle through JNI and displays `/health`, `/metrics`
and `/players` JSON. The snapshot is isolated from running servers. No network
or storage permissions are required.

## Build

Requirements: Android SDK platform 36, build-tools 36+, NDK (tested with
30.0.14904198), Gradle 8.13, JDK 17 or 21 and the pinned Rust toolchain.
From the repository root:

```bash
rustup target add --toolchain nightly-2026-08-21 x86_64-linux-android aarch64-linux-android
python scripts/build-android-jni.py --target x86_64-linux-android
python scripts/build-android-jni.py --target aarch64-linux-android
gradle -p android assembleDebug
```

`local.properties` with `sdk.dir=...` or `ANDROID_HOME`/`ANDROID_SDK_ROOT` selects
the SDK. The generated `libbcore_jni.so` and Gradle/APK outputs are ignored by
Git and must not be committed; rebuild them from source.

Gradle packages all staged ABIs from `app/src/main/jniLibs` and fails if there
are none. Rebuild each ABI after changing Rust code. The APK is written to
`android/app/build/outputs/apk/debug/app-debug.apk`. The x86_64 emulator
check covers launch and Refresh; arm64-v8a has been built and inspected only.

## Host JVM smoke test

From the repository root, with the default Cargo target directory:

```sh
cargo +nightly-2026-08-21 build --release --locked -p bcore-jni
javac -d target android/app/src/main/java/dev/bcore/app/NativeStatus.java android/NativeStatusSmoke.java
java -ea -Xcheck:jni -cp target -Djava.library.path=target/release NativeStatusSmoke
```

This calls all 13 methods, compares the default and handle-based responses,
and checks invalid paths and handles, including repeated destruction.

## JNI surface

`dev.bcore.app.NativeStatus` (native symbols in `crates/bcore-jni/src/lib.rs`):

- `abiVersion()` / `createServer()` / `createServerWithViewDistance(int)`
- `destroyServer(long)`
- `healthJson(long)` / `metricsJson(long)` / `playersJson(long)`
- `serverProtocol(long)` / `serverDataVersion(long)`
- `responseJson(long, String)`
- `defaultHealthJson()` / `defaultMetricsJson()` / `defaultPlayersJson()`

Only read-only status/JSON calls cross JNI; there are no gameplay or world
mutation entry points. This is a status shell and build smoke target, not a full
mobile Minecraft client or packaged release APK.
