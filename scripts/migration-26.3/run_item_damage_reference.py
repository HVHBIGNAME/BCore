"""Compare native dropped-item damage, fire, contact order, merging and save/load."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import runpy

from run_survival_reference import ROOT, capture


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    reader = runpy.run_path(str(ROOT / "scripts/jigsaw-reference/capture.py"))["NbtReader"]
    result = {"schema": "bcore.item-damage.v1", "repeat_matches": True}
    for version, count in (("26.2", 1536), ("26.3", 1657)):
        digest, data = capture(args.preparation, version, "ItemDamageReference")
        data["saves"] = [reader(bytes.fromhex(raw)).root() for raw in data["saves"]]
        if data["defaults"]["items"] != count:
            raise ValueError(f"incomplete {version} item registry")
        sizes = {"damage": 105, "crossings": 288, "timers": 252, "paths": 60, "merging": 72,
                 "saves": 6, "packets": 14}
        for key, size in sizes.items():
            if len(data[key]) != size:
                raise ValueError(f"{version} {key}: expected {size}, got {len(data[key])}")
        result[version] = {"jar_sha256": digest, "defaults": data.pop("defaults"), "packets": data.pop("packets")}
        if result.setdefault("rules", data) != data:
            raise ValueError(f"damage rules differ: {[k for k in data if data[k] != result['rules'].get(k)]}")
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
