"""Compile/run the native 26.3 feature/state catalog reference probe."""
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
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    release, java = core.environment(args.preparation, "26.3")
    javac = os.environ.get("JAVAC") or shutil.which("javac")
    if javac is None:
        raise SystemExit("javac is required")
    build = ROOT / "target/feature-catalog-reference-classes"
    build.mkdir(parents=True, exist_ok=True)
    sources = [
        ROOT / "scripts/TreeReference.java",
        ROOT / "scripts/migration-26.3/NativeWorldgenRegistries.java",
        ROOT / "scripts/migration-26.3/FeatureCatalogReference.java",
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
    subprocess.run([javac, "--release", "21", "-d", str(build), *map(str, sources)], check=True)
    result = subprocess.run(
        [
            str(java),
            "-Xmx2G",
            "-XX:ActiveProcessorCount=2",
            "-cp",
            classpath,
            "FeatureCatalogReference",
            str(ROOT / release["jar"]["path"]),
        ],
        check=False,
        capture_output=True,
        text=True,
    )
    if result.returncode:
        raise SystemExit(f"java exit {result.returncode}: {result.stderr[-4000:]}\n{result.stdout[-1000:]}")
    marker = "FEATURE_CATALOG_REFERENCE="
    lines = [line.split(marker, 1)[1] for line in result.stdout.splitlines() if marker in line]
    if len(lines) != 1:
        raise SystemExit(f"missing catalog record: {result.stdout[-1000:]}")
    args.output.write_text(lines[0] + "\n", encoding="utf-8")
    print(f"wrote {args.output} ({args.output.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
