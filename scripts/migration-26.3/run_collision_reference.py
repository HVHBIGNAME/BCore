"""Collect per-state static collision boxes for both authenticated server releases."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

import core

ROOT = core.ROOT
SCRIPTS = ROOT / "scripts"


def capture(preparation: Path, version: str) -> dict:
    release, java = core.environment(preparation, version)
    sources = [SCRIPTS / "TreeReference.java",
               SCRIPTS / ("migration-26.3" if version == "26.3" else "") / "NativeWorldgenRegistries.java",
               SCRIPTS / "migration-26.3/CollisionReference.java"]
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="collision-") as temporary:
        build = Path(temporary)
        subprocess.run([os.environ.get("JAVAC", "javac"), "--release", "21", "-d", build, *sources],
                       cwd=build, check=True)
        cp = os.pathsep.join(map(str, [build, ROOT / release["jar"]["path"],
                                       *[ROOT / lib["path"] for lib in release["libraries"].values()]]))
        previous = None
        for _ in range(2):
            job = subprocess.run([java, "-Xmx1G", "-XX:ActiveProcessorCount=2", "-cp", cp,
                                  "CollisionReference"], cwd=build, text=True,
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=180)
            records = [line.split("COLLISION=", 1)[1] for line in job.stdout.splitlines() if "COLLISION=" in line]
            if job.returncode or len(records) != 1:
                raise RuntimeError(job.stdout[-3000:])
            data = json.loads(records[0])
            if previous is not None and data != previous:
                raise ValueError(f"{version} collision captures differ")
            previous = data
    data["jar_sha256"] = release["jar"]["sha256"]
    data["protocol"] = release["identity"]["protocol_version"]
    print(version, "states", len(data["ids"]), "dynamic/offset", data["ids"].count(-1),
          "shapes", len(data["shapes"]), "fluid states", len(data["fluids"]), "clips", len(data["clips"]))
    return data


def ranges(values: list[int]) -> list[list[int]]:
    result = []
    for index, value in enumerate(values):
        if result and result[-1][1] == value:
            result[-1][0] = index
        else:
            result.append([index, value])
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    result = {"schema": "bcore.static-collision.v1", "shapes": []}
    index = {}
    for version in ("26.2", "26.3"):
        data = capture(args.preparation, version)
        ids = {-1: -1}
        for i, boxes in enumerate(data.pop("shapes")):
            signature = tuple(tuple(box) for box in boxes)
            if signature not in index:
                index[signature] = len(result["shapes"])
                result["shapes"].append(boxes)
            ids[i] = index[signature]
        # Each run ends at an inclusive native state ID. -1 is context-dependent.
        data["runs"] = ranges([ids[i] for i in data.pop("ids")])
        result[version] = data
    payload = (json.dumps(result, separators=(",", ":"), sort_keys=True) + "\n").encode()
    args.output.write_bytes(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
