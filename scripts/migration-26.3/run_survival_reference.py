"""Verify the pinned player rules and play packets in two fresh JVMs per release."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import tempfile
from collections.abc import Callable
from pathlib import Path

import core

ROOT = core.ROOT
SCRIPTS = ROOT / "scripts"


def probe_sources(version: str, probe: str) -> list[Path]:
    sources = [
        SCRIPTS / path
        for path in (
            "TreeReference.java",
            "TreeEffectReference.java",
            "NativeEntityLevel.java",
            "native-generation-reference/NativeAccess.java",
            "migration-26.2/ProtocolSchema.java",
            "migration-26.2/BlockActionReference.java",
            "migration-26.3/SurvivalReference.java",
            ("migration-26.3/" if version == "26.3" else "")
            + "NativeWorldgenRegistries.java",
        )
    ]
    if probe != "SurvivalReference":
        sources.append(SCRIPTS / "migration-26.3" / f"{probe}.java")
    if probe == "DoubleChestReference":
        sources.append(SCRIPTS / "migration-26.3" / "ChestReference.java")
    if probe in (
        "ItemDamageReference",
        "PlayerDropReference",
        "CreativeDropReference",
        "ItemFlowReference",
        "GameRuleReference",
    ):
        sources.append(SCRIPTS / "migration-26.3" / "ItemDropReference.java")
    if probe in ("ItemCatalogReference", "CreativePatchReference"):
        sources.append(SCRIPTS / "migration-26.3" / "ChestLootReference.java")
    if probe == "LightCatalogReference":
        sources.extend(
            [
                SCRIPTS / "BaseFeatureReference.java",
                SCRIPTS / "lighting-reference/LightingReference.java",
            ]
        )
    return sources


def capture(
    preparation: Path,
    version: str,
    probe: str = "SurvivalReference",
    *,
    normalize: Callable[[dict], None] | None = None,
) -> tuple[str, dict]:
    release, java = core.environment(preparation, version)
    sources = probe_sources(version, probe)
    with tempfile.TemporaryDirectory(
        dir=ROOT / "target", prefix="survival-"
    ) as temporary:
        build = Path(temporary)
        subprocess.run(
            [
                os.environ.get("JAVAC", "javac"),
                "--release",
                "21",
                "-d",
                build,
                *sources,
            ],
            cwd=build,
            check=True,
        )
        cp = os.pathsep.join(
            map(
                str,
                [
                    build,
                    ROOT / release["jar"]["path"],
                    *[ROOT / lib["path"] for lib in release["libraries"].values()],
                ],
            )
        )
        previous = None
        for _ in range(2):
            job = subprocess.run(
                [
                    java,
                    "-Xmx1G",
                    "-XX:ActiveProcessorCount=2",
                    "-cp",
                    cp,
                    probe,
                    version,
                ],
                cwd=build,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                timeout=180,
            )
            records = [
                line.split("SURVIVAL=", 1)[1]
                for line in job.stdout.splitlines()
                if "SURVIVAL=" in line
            ]
            if job.returncode or len(records) != 1:
                raise RuntimeError(job.stdout[-4000:])
            data = json.loads(records[0])
            if normalize is not None:
                normalize(data)
            if previous is not None and data != previous:
                raise ValueError(f"{version} {probe} captures differ")
            previous = data
    core.environment(preparation, version)
    summary = {k: len(v) if isinstance(v, (dict, list)) else v for k, v in data.items()}
    print(version, probe, "two matching runs", summary, flush=True)
    return release["jar"]["sha256"], data


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    result = {"schema": "bcore.player.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version)
        result[version] = {
            "jar_sha256": digest,
            "packets": data.pop("packets"),
            "landings": data["motion"].pop("landings"),
        }
        if result.setdefault("rules", data) != data:
            raise ValueError(
                f"player rules differ: {[k for k, v in data.items() if result['rules'].get(k) != v]}"
            )
    payload = (
        json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n"
    ).encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
