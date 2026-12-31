"""Pin per-state contact predicates and player environmental rules on 26.2 and 26.3."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

from run_collision_reference import ranges
from run_survival_reference import ROOT, capture


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    result = {"schema": "bcore.environment.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "EnvironmentReference")
        states = data.pop("states")
        result[version] = {
            "jar_sha256": digest, "packets": data.pop("packets"), "heights": data.pop("heights"),
            "predicates": ranges([suffocating + 2 * sturdy for suffocating, sturdy, *_ in states]),
            "fluids_sha256": hashlib.sha256(bytes(v for row in states for v in row[2:])).hexdigest(),
        }
        if result.setdefault("rules", data) != data:
            raise ValueError(f"environment rules differ: {data}")
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
