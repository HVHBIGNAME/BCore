"""Derive versioned loot observations from both vanilla reloadable registries."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

from run_survival_reference import ROOT, capture

BASE = ROOT / "crates/bcore-worldgen/data/loot_26_2"
CHESTS = "minecraft:chests/"
MAPS = {CHESTS + name for name in ("shipwreck_map", "underwater_ruin_big", "underwater_ruin_small")}
CAMPS = {CHESTS + f"abandoned_camp_{kind}_chest" for kind in ("common", "secret")}
PATCHES = {"minecraft:" + key for key in (
    "damage", "enchantments", "stored_enchantments", "instrument", "potion_contents",
    "suspicious_stew_effects", "ominous_bottle_amplifier",
)}


def normalized(value):
    """Express the 777 single-or-list wrappers in the 776 table vocabulary."""
    if isinstance(value, list):
        return [normalized(v) for v in value]
    if not isinstance(value, dict):
        return value
    result = {k: normalized(v) for k, v in value.items() if k not in ("modifier", "condition")}
    for field, kind in (("modifier", "function"), ("condition", "condition")):
        if field not in value:
            continue
        entries = value[field]
        rows = []
        for row in entries if isinstance(entries, list) else [entries]:
            converted = normalized(row)
            converted[kind] = converted.pop("type")
            rows.append(converted)
        result[kind + "s"] = rows
    return result


def verify_baseline(data: dict) -> None:
    tables = json.loads((BASE / "tables.json").read_bytes())
    if {k: v for k, v in tables.items() if k.startswith(CHESTS)} != data["tables"]:
        raise ValueError("historical chest table export differs")
    for name in ("items", "enchantment", "instrument"):
        catalog = json.loads((BASE / (name + ".json")).read_bytes())
        if name == "items":
            values = {row["key"]: row["components"]["persistent"] for row in catalog["items_native_order"]}
            if values != data["items"]:
                raise ValueError("historical item defaults differ")
            key = "item"
        else:
            key = name.upper()
            if [[row["key"], row["value"]] for row in catalog["values_native_order"]] != data[key]:
                raise ValueError(f"historical {name} holder order or value differs")
        if {row["tag"]: row["members_native_order"] for row in catalog["tags"]} != data[key + "_tags"]:
            raise ValueError(f"historical {name} tag membership or order differs")


def verify_compatibility(old: dict, new: dict) -> None:
    if new["tables"].keys() - old["tables"].keys() != CAMPS or old["tables"].keys() - new["tables"].keys():
        raise ValueError("unexpected changes in chest table membership")
    changed = {k for k, table in old["tables"].items() if normalized(new["tables"][k]) != table}
    if changed != MAPS:
        raise ValueError(f"unexpected changes to shared tables: {sorted(changed)}")
    defaults = PATCHES | {"minecraft:" + key for key in ("max_stack_size", "max_damage", "enchantable", "unbreakable")}
    for key, item in old["items"].items():
        if any(item.get(k) != new["items"][key].get(k) for k in defaults):
            raise ValueError(f"changed default for {key}")
    for key in ("ENCHANTMENT_tags", "INSTRUMENT", "INSTRUMENT_tags", "fills", "mineshaft", "samples"):
        if new[key] != old[key]:
            raise ValueError(f"incompatible {key}")
    # Combat effects do not participate in enchantment selection.
    for (name, a), (other, b) in zip(old["ENCHANTMENT"], new["ENCHANTMENT"], strict=True):
        if name != other or any(a.get(k) != b.get(k) for k in (a.keys() | b.keys()) - {"effects"}):
            raise ValueError(f"changed enchantment selection for {name}")
    for tag, members in old["item_tags"].items():
        if tag.startswith("minecraft:enchantable/") and set(members) != set(new["item_tags"][tag]) & old["items"].keys():
            raise ValueError(f"changed enchantment eligibility for {tag}")
    if set(old["fills"]) | {CHESTS + "abandoned_mineshaft"} != old["tables"].keys() - MAPS:
        raise ValueError("missing seeded fills")
    if new["mineshaft"]["minecraft:plains"] == new["mineshaft"]["minecraft:sulfur_caves"]:
        raise ValueError("biome predicate was not exercised")
    if set(new["samples"]) != PATCHES or any(set(d["packets"]) != PATCHES for d in (old, new)):
        raise ValueError("missing component packet samples")


def compact(captures: dict) -> dict:
    old, new = captures["26.2"], captures["26.3"]
    verify_baseline(old)
    verify_compatibility(old, new)
    result = {"schema": "bcore.chest-loot.v1", "repeat_matches": True,
              "with_and_without_player_match": True, "luck": 0.0,
              "fills": old["fills"], "mineshaft": old["mineshaft"], "samples": old["samples"]}
    for version, data in captures.items():
        result[version] = {
            "jar_sha256": data["jar_sha256"], "packets": data["packets"],
            "counts": {k: len(data[k]) for k in ("items", "item_tags", "ENCHANTMENT", "INSTRUMENT", "tables")},
            "excluded": sorted(MAPS | (CAMPS if version == "26.3" else set())),
        }
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    captures = {}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "ChestLootReference")
        captures[version] = {"jar_sha256": digest, **data}
    result = compact(captures)
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
