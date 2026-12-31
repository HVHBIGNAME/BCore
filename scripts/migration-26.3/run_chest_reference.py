"""Compare native 27-slot menus, inventory bindings, block predicates and play packets."""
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
    result = {"schema": "bcore.chest-menu.v1", "repeat_matches": True}
    limits = None
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "ChestReference")
        registry = ROOT / "crates/bcore-registry/data" / f"registries_{version.replace('.', '_')}.json"
        entries = json.loads(registry.read_bytes())["registries"]["ITEM"]
        sizes = data.pop("limits")
        if limits is not None and any(sizes.get(k) != v for k, v in limits.items()):
            raise ValueError("shared item limits changed")
        limits = sizes
        result[version] = {
            "jar_sha256": digest, "packets": data.pop("packets"),
            "conductors": ranges([int(value) for value in data.pop("conductors")]),
            "limits": ranges([sizes[row["key"]] for row in entries]),
        }
        if result.setdefault("rules", data) != data:
            raise ValueError("chest menu rules differ between releases")
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
