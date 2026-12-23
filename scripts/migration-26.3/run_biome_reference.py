"""Compile and run the native 26.3 multi-noise biome reference helper."""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import subprocess

import core

ROOT = core.ROOT


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--seed", default="846692123413862008")
    parser.add_argument("--profile", default="overworld")
    args = parser.parse_args()
    release, java = core.environment(args.preparation, "26.3")
    javac = os.environ.get("JAVAC") or shutil.which("javac")
    if javac is None:
        raise SystemExit("javac is required")
    build = ROOT / "target/biome-reference-classes"
    build.mkdir(parents=True, exist_ok=True)
    sources = [
        ROOT / "scripts/migration-26.3/DensityReference.java",
        ROOT / "scripts/migration-26.3/BiomeReference.java",
    ]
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
        [javac, "--release", "21", "-d", str(build), *map(str, sources)],
        check=True,
    )
    subprocess.run(
        [
            str(java),
            "-Xmx1G",
            "-XX:ActiveProcessorCount=2",
            "-cp",
            classpath,
            "BiomeReference",
            args.seed,
            args.profile,
        ],
        check=True,
    )


if __name__ == "__main__":
    main()
