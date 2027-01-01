"""Check chest placement, neighbor changes, block loot and container removal on 776/777."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import zipfile

import core
from run_survival_reference import ROOT, capture


def block_loot(preparation: Path, version: str) -> dict[str, str]:
    release, _ = core.environment(preparation, version)
    hashes = {}
    with zipfile.ZipFile(ROOT / release["jar"]["path"]) as jar:
        for name in ("chest", "trapped_chest"):
            raw = jar.read(f"data/minecraft/loot_table/blocks/{name}.json")
            entry = {"type": "minecraft:item", "name": "minecraft:" + name}
            pool = {"entries": [entry], "rolls": 1}
            copy = {"include": ["minecraft:custom_name"], "source": "block_entity"}
            if version == "26.2":
                pool["conditions"] = [{"condition": "minecraft:survives_explosion"}]
                entry["functions"] = [{"function": "minecraft:copy_components", **copy}]
            else:
                pool["condition"] = {"type": "minecraft:survives_explosion"}
                entry["modifier"] = {"type": "minecraft:copy_components", **copy}
            expected = {"type": "minecraft:block", "pools": [pool], "random_sequence": "minecraft:blocks/" + name}
            if json.loads(raw) != expected:
                raise ValueError(f"unknown {version} {name} loot rules")
            hashes[name] = hashlib.sha256(raw).hexdigest()
    return hashes


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    result = {"schema": "bcore.chest-edit.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "ChestEditReference")
        if len(data["placements"]) != 1512 or len(data["removals"]) != 20 or len(data["states"]) != 48:
            raise ValueError(f"incomplete chest cases for {version}")
        if len(data["events"]) != 4 or len(data["rewards"]) != 10 or len(data["packets"]) != 57:
            raise ValueError(f"incomplete chest effects for {version}: {data['events']}")
        if len(data["retained"]) != 4 or any(len(row[2]) != 4 for row in data["retained"]):
            raise ValueError(f"incomplete retained chunk views for {version}")
        if sorted(data["update_order"]) != list(range(6)):
            raise ValueError(f"incomplete update order for {version}")
        if len(data["ids"]) != 53 or len(data["updates"]) != 48 or any(
                len(faces) != 6 or any(len(row) != 53 for row in faces) for faces in data["updates"]):
            raise ValueError(f"incomplete neighbor or packet cases for {version}")
        result[version] = {"jar_sha256": digest, "loot_sha256": block_loot(args.preparation, version),
                           "ids": data.pop("ids"), "packets": data.pop("packets")}
        if result.setdefault("rules", data) != data:
            raise ValueError(f"chest edit differences: {[k for k in data if data[k] != result['rules'].get(k)]}")
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
