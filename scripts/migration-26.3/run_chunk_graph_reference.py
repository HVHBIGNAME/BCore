"""Capture native chunk statuses, generation/loading pyramids and ticket levels on 776 and 777."""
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
SOURCES = [ROOT / "scripts" / path for path in (
    "TreeReference.java", "FeatureDependencyReference.java", "migration-26.3/ChunkGraphReference.java",
)]


def capture(preparation: Path, version: str, build: Path) -> dict:
    release, java = core.environment(preparation, version)
    cp = os.pathsep.join(map(str, [build, ROOT / release["jar"]["path"],
                                   *[ROOT / lib["path"] for lib in release["libraries"].values()]]))
    previous = None
    for _ in range(2):
        job = subprocess.run([java, "-Xmx1G", "-XX:ActiveProcessorCount=2", "-cp", cp, "ChunkGraphReference"],
                             cwd=build, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=180)
        records = [s.split("CHUNK_GRAPH=", 1)[1] for s in job.stdout.splitlines() if "CHUNK_GRAPH=" in s]
        if job.returncode or len(records) != 1:
            raise RuntimeError(job.stdout[-4000:])
        graph = json.loads(records[0])
        if previous is not None and graph != previous:
            raise ValueError(f"{version} chunk graph captures differ")
        previous = graph
    core.environment(preparation, version)
    names = [s["name"] for s in graph["statuses"]]
    tickets = graph["tickets"]
    rows = tickets.pop("by_level")
    if set(names) != set(tickets["by_status"]) or len(rows) != 256:
        raise ValueError(f"{version} incomplete ticket table")
    # Each row starts a new inclusive range. Retain every change of any of the five values.
    tickets["ranges"] = [[i, *row] for i, row in enumerate(rows) if i == 0 or row != rows[i - 1]]
    graph.update(jar_sha256=release["jar"]["sha256"], protocol=release["identity"]["protocol_version"])
    print(version, "two matching runs", names, tickets["ranges"], flush=True)
    return graph


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    result = {"schema": "bcore.chunk-graph.v1", "repeat_matches": True,
              "sources_sha256": {p.name: core.native.digest(p) for p in SOURCES}}
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="chunk-graph-") as tmp:
        build = Path(tmp)
        subprocess.run([os.environ.get("JAVAC", "javac"), "--release", "21", "-d", build, *SOURCES],
                       cwd=build, check=True)
        for version in ("26.2", "26.3"):
            result[version] = capture(args.preparation, version, build)
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
