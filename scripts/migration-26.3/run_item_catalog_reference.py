"""Capture the 777 gameplay catalog and compare every plain stack with both native codecs."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path

from run_chest_loot_reference import BASE, compact, normalized
from run_survival_reference import ROOT, capture

PACKETS = ("inventory", "creative", "cursor", "slot", "metadata", "click")


def serialize(value) -> bytes:
    return (json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False) + "\n").encode()


def tags(mapping: dict) -> list:
    return [{"tag": k, "members_native_order": v} for k, v in sorted(mapping.items())]


def catalog(version: str, data: dict) -> dict:
    release = json.loads((ROOT / f"crates/bcore-registry/data/registries_{version.replace('.', '_')}.json").read_bytes())
    registry = release["registries"]
    if release["minecraft"] != version or release["jar_sha256"] != data["jar_sha256"]:
        raise ValueError(f"{version} registry identity mismatch")
    for key, field in (("DATA_COMPONENT_TYPE", "component_types"), ("POTION", "potions")):
        if registry[key] != data[field]:
            raise ValueError(f"{version} registry order changed: {key}")
    if data["potions"] != [{k: row[k] for k in ("id", "key")} for row in json.loads((BASE / "potions.json").read_bytes())]:
        raise ValueError(f"{version} potion IDs differ from the common codec")
    rows = []
    for idx, (native, row) in enumerate(zip(registry["ITEM"], data["rows"], strict=True)):
        item, key, limit, transient = row
        if item != idx or native != {"id": item, "key": key} or transient:
            raise ValueError(f"{version} item identity or transient default: {row}")
        defaults = data["items"][key]
        if limit != (1 if key == "minecraft:air" else defaults["minecraft:max_stack_size"]):
            raise ValueError(f"{version} stack limit differs: {key}")
        rows.append({"key": key, "id": item, "max_stack_size": limit,
                     "components": {"persistent": defaults, "unserialized_transient_types": transient}})
    result = {"items_native_order": rows, "tags": tags(data["item_tags"])}
    if version == "26.2":
        if result != json.loads((BASE / "items.json").read_bytes()):
            raise ValueError("historical 26.2 item export changed")
    else:
        result.update({key: release[key] for key in ("minecraft", "jar_sha256", "protocol", "data_version")})
        result["block_entity_items"] = data["block_entities"]
    return result


def wire(version: str, data: dict) -> dict:
    packets = dict(data["wire"])
    result = {"jar_sha256": data["jar_sha256"], "columns": [], "payloads": []}
    if version == "26.3":
        result["exclusive"] = packets.pop("exclusive")
    for _, key, _, _ in data["rows"][1:]:
        row = [packets.pop(f"{kind}/{key}") for kind in PACKETS]
        columns = [entry[:2] for entry in row]
        if result["columns"] and result["columns"] != columns:
            raise ValueError(f"{version} packet identity mismatch for {key}")
        result["columns"] = columns
        result["payloads"].append([entry[2] for entry in row])
    if packets:
        raise ValueError(f"unexpected {version} packet samples")
    return result


def exports(captures: dict) -> dict[str, bytes]:
    if compact(captures) != json.loads((ROOT / "crates/bcore-worldgen/tests/data/chest_loot_26_3.json").read_bytes()):
        raise ValueError("paired Java chest results changed")
    old, new = captures["26.2"], captures["26.3"]
    catalog("26.2", old)
    items = catalog("26.3", new)
    sizes = Counter(limit for _, key, limit, _ in new["rows"] if key not in old["items"])
    if sizes != {1: 2, 16: 19, 64: 100} or len(new["items"]) != 1658 or len(new["item_tags"]) != 236:
        raise ValueError("unexpected 26.3 item coverage")
    return {
        "items.json": serialize(items),
        "enchantment.json": serialize({"values_native_order": [{"key": key, "value": value}
                                                               for key, value in new["ENCHANTMENT"]],
                                        "tags": tags(new["ENCHANTMENT_tags"])}),
        "registry-types.json": serialize({"DATA_COMPONENT_TYPE": new["component_types"]}),
        "chests.json": serialize(normalized(new["tables"])),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    directory = args.output.with_suffix("")
    if (args.output.resolve().parent != ROOT / "target" or args.output.suffix != ".json"
            or args.output.exists() or directory.exists()):
        parser.error("use an unused .json path and stem directly under target/")
    captures = {}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "ItemCatalogReference")
        captures[version] = {"jar_sha256": digest, **data}
    files = exports(captures)
    hashes = {name: hashlib.sha256(data).hexdigest() for name, data in files.items()}
    payload = serialize({"schema": "bcore.item-catalog.v1", "repeat_matches": True, "files_sha256": hashes,
                         **{version: wire(version, data) for version, data in captures.items()}})
    directory.mkdir()
    for name, data in files.items():
        with (directory / name).open("xb") as output:
            output.write(data)
        print(name, len(data), hashes[name])
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
