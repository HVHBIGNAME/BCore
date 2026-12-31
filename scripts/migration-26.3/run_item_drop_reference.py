"""Capture dropped-item NBT, motion, search timing and merging on both releases."""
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
    result = {"schema": "bcore.item-drop.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "ItemDropReference")
        data["saves"] = [reader(bytes.fromhex(raw)).root() for raw in data["saves"]]
        if len(data["saves"]) != 4 or len(data["merge"]) != 52 or len(data["search"]) != 6:
            raise ValueError(f"incomplete item entity capture for {version}")
        if len(data["tick_merge"]) != 18 or len(data["speed_factors"]) != 18:
            raise ValueError(f"incomplete item tick capture for {version}")
        if len(data["motion"]) != 11 or any(len(rows) != 90 for rows in data["motion"].values()):
            raise ValueError(f"incomplete item motion capture for {version}")
        if len(data["depths"]) != 28 or len(data["water"]) != 7 or len(data["lava"]) != 7:
            raise ValueError(f"incomplete fluid capture for {version}")
        for fluid in ("WATER", "LAVA"):
            speeds = {row[6] for row in data["depths"] if row[0] == fluid}
            if len(speeds) != 2:
                raise ValueError(f"expected both dry and buoyant motion for {fluid} on {version}")
        if len(data["impacts"]) != 264 or len(data["velocities"]) != 28 or len(data["packets"]) != 56:
            raise ValueError(f"incomplete impacts or packet samples for {version}")
        result[version] = {"jar_sha256": digest, "packets": data.pop("packets"),
                           "bounce": data.pop("bounce"), "impacts": data.pop("impacts")}
        if result.setdefault("rules", data) != data:
            raise ValueError(f"drop rules differ: {[k for k in data if data[k] != result['rules'].get(k)]}")
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
