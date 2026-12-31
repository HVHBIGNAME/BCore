"""Capture native player inventory, equipment, abilities, effects and food tags."""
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
    result = {"schema": "bcore.player-data.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "PlayerDataReference")
        result[version] = {"jar_sha256": digest}
        modes = data.pop("modes")
        for key, raw in modes.items():
            modes[key] = reader(bytes.fromhex(raw)).root()
        for key in ("empty", "occupied"):
            data[key] = reader(bytes.fromhex(data[key])).root()
        data["modes"] = modes
        if result.setdefault("rules", data) != data:
            raise ValueError("player data codecs differ between releases")
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
