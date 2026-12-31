"""Compare native paired chests, menu actions, opener events and trapped chest signals."""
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
    result = {"schema": "bcore.double-chest.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "DoubleChestReference")
        result[version] = {"jar_sha256": digest, "packets": data.pop("packets")}
        for name in ("CHEST_factory", "TRAPPED_CHEST_factory"):
            for field in ("empty", "saved", "update"):
                data[name][field] = reader(bytes.fromhex(data[name][field])).root()
        if data["rows"] != 6 or len(data["layout"]) != 90 or len(data["combinations"]) != 16:
            raise ValueError(f"incomplete capture for {version}")
        if result.setdefault("rules", data) != data:
            raise ValueError(f"double chest rules differ: {[k for k, v in data.items() if result['rules'].get(k) != v]}")
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
