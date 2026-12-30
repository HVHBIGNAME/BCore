#!/usr/bin/env python3
"""Build libbcore_jni.so for Android and stage it under android/app/src/main/jniLibs."""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]

TARGETS = {
    "x86_64-linux-android": ("x86_64", "x86_64-linux-android21-clang"),
    "aarch64-linux-android": ("arm64-v8a", "aarch64-linux-android21-clang"),
    "armv7-linux-androideabi": ("armeabi-v7a", "armv7a-linux-androideabi21-clang"),
}


def find_ndk() -> Path:
    candidates: list[Path] = []
    for key in ("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"):
        if os.environ.get(key):
            candidates.append(Path(os.environ[key]))
    for key in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        if os.environ.get(key):
            ndk_root = Path(os.environ[key]) / "ndk"
            if ndk_root.is_dir():
                candidates.extend(sorted(ndk_root.iterdir(), reverse=True))
    local_low = Path.home() / "AppData/Local/Android/Sdk/ndk"
    if local_low.is_dir():
        candidates.extend(sorted(local_low.iterdir(), reverse=True))
    for candidate in candidates:
        if (candidate / "toolchains/llvm/prebuilt").is_dir():
            return candidate.resolve()
    raise SystemExit("Android NDK not found; set ANDROID_NDK_HOME or ANDROID_HOME")


def find_clang(ndk: Path, clang_name: str) -> Path:
    prebuilt = ndk / "toolchains/llvm/prebuilt"
    hosts = [p for p in prebuilt.iterdir() if p.is_dir()]
    for host in hosts:
        for suffix in ((".cmd", "") if os.name == "nt" else ("",)):
            path = host / "bin" / (clang_name + suffix)
            if path.exists():
                return path
    raise SystemExit(f"clang {clang_name} not found under {prebuilt}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--target",
        choices=sorted(TARGETS),
        default="x86_64-linux-android",
    )
    parser.add_argument("--toolchain", default="nightly-2026-08-21")
    parser.add_argument("-j", "--jobs", type=int, default=2)
    parser.add_argument("--no-copy", action="store_true")
    args = parser.parse_args()

    abi, clang_name = TARGETS[args.target]
    ndk = find_ndk()
    linker = find_clang(ndk, clang_name)
    env = os.environ.copy()
    env[f"CARGO_TARGET_{args.target.upper().replace('-', '_')}_LINKER"] = str(linker)
    command = [
        "cargo",
        f"+{args.toolchain}",
        "build",
        "-p",
        "bcore-jni",
        "--target",
        args.target,
        "--release",
        "--locked",
        "-j",
        str(args.jobs),
    ]
    print("+", " ".join(command), flush=True)
    subprocess.run(command, cwd=ROOT, env=env, check=True)
    target_root = (ROOT / env.get("CARGO_TARGET_DIR", "target")).resolve()
    built = target_root / args.target / "release/libbcore_jni.so"
    if not built.is_file():
        raise SystemExit(f"missing built library: {built}")
    print(f"built {built} ({built.stat().st_size} bytes) for ABI {abi} with {linker}")
    if not args.no_copy:
        staged = ROOT / "android/app/src/main/jniLibs" / abi / "libbcore_jni.so"
        staged.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(built, staged)
        print(f"staged {staged}")


if __name__ == "__main__":
    main()
