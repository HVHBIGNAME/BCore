"""Compile and run the native 26.3 NormalNoise reference helper."""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import sys

import core

ROOT = core.ROOT


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--seed", default="846692123413862008")
    parser.add_argument("--name", default="minecraft:continentalness")
    parser.add_argument("--base-octave", default="-9")
    parser.add_argument("--octave-count", default="9")
    parser.add_argument("--base-amplitude", default="0.8880832896205223")
    parser.add_argument("--modifiers", default="1,1,2,2,2,1,1,1,1")
    args = parser.parse_args()
    release, java = core.environment(args.preparation, "26.3")
    javac = os.environ.get("JAVAC")
    if javac is None:
        import shutil

        javac = shutil.which("javac")
    if javac is None:
        raise SystemExit("javac is required")
    build = ROOT / "target/noise-reference-classes"
    build.mkdir(parents=True, exist_ok=True)
    source = ROOT / "scripts/migration-26.3/NoiseReference.java"
    classpath = os.pathsep.join(
        map(
            str,
            [
                build,
                ROOT / release["jar"]["path"],
                *[ROOT / row["path"] for row in release["libraries"].values()],
            ],
        )
    )
    subprocess.run(
        [javac, "--release", "21", "-d", str(build), str(source)],
        check=True,
    )
    modifiers = [x for x in args.modifiers.split(",") if x]
    extra = []
    for index, value in enumerate(modifiers):
        extra.extend([str(index), value])
    subprocess.run(
        [
            str(java),
            "-Xmx512M",
            "-XX:ActiveProcessorCount=2",
            "-cp",
            classpath,
            "NoiseReference",
            args.seed,
            args.name,
            args.base_octave,
            args.octave_count,
            args.base_amplitude,
            *extra,
        ],
        check=True,
    )


if __name__ == "__main__":
    main()
