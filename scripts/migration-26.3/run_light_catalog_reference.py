"""Verify the historical lighting export and capture all 26.3 states in native order."""
import argparse
import json
from pathlib import Path

from run_survival_reference import ROOT, capture


def expand(rows):
    states = []
    for start, end, *values in rows:
        if start != len(states) or not start < end <= 35723:
            raise ValueError("non-contiguous state range")
        states.extend([values] * (end - start))
    return states


def verify_shared(old, updates, data):
    mapping = ROOT / "crates/bcore-registry/data/state-mapping_26_2_to_26_3.json"
    ids = json.loads(mapping.read_bytes())
    shapes = [old["shape_boxes_hex"].index(boxes) for boxes in data["shape_boxes_hex"]]
    for index, row in enumerate(data["occludes"]):
        if sorted(shapes[j] for j in row) != old["occludes"][shapes[index]]:
            raise ValueError(f"occlusion mismatch for shape {index}")
    modern = expand(data["state_ranges"])
    flags = expand(data["update_state_ranges"])
    if len(modern) != data["state_count"] or len(flags) != len(modern):
        raise ValueError("incomplete state coverage")
    previous = expand(updates["update_state_ranges"])
    for i, row in enumerate(expand(old["state_ranges"])):
        native = ids[str(i)]
        actual = modern[native]
        if row != actual[:3] + [shapes[j] for j in actual[3:]] or flags[native] != previous[i]:
            raise ValueError(f"lighting mismatch for state {i} -> {native}")
    for key, climate in old["climates"].items():
        if data["climates"][key] != climate:
            raise ValueError(f"climate mismatch for {key}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    base = ROOT / "crates/bcore-worldgen/data"
    old = json.loads((base / "lighting_catalog_26_2.json").read_bytes())
    updates = json.loads((base / "lighting_updates_26_2.json").read_bytes())
    digest, legacy = capture(args.preparation, "26.2", "LightCatalogReference")
    if digest != old["jar_sha256"] or legacy.pop("update_state_ranges") != updates["update_state_ranges"]:
        raise ValueError("legacy update flags differ")
    for key, value in legacy.items():
        if old[key] != value:
            raise ValueError(f"legacy lighting mismatch: {key}")
    digest, data = capture(args.preparation, "26.3", "LightCatalogReference")
    if data["state_count"] != 35723 or len(data["climates"]) != 67 or data["directions"] != old["directions"]:
        raise ValueError("unexpected 26.3 lighting catalog")
    verify_shared(old, updates, data)
    data.update(minecraft="26.3", protocol=777, jar_sha256=digest, repeat_matches=True)
    with args.output.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(data, out, sort_keys=True, separators=(",", ":"), allow_nan=False)
        out.write("\n")


if __name__ == "__main__":
    main()
