"""Capture version-specific fluid gradients and dropped-item motion over fixed cells."""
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
    result = {"schema": "bcore.item-flow.v1", "repeat_matches": True}
    for version, states in (("26.2", 32366), ("26.3", 35723)):
        digest, data = capture(args.preparation, version, "ItemFlowReference")
        if data["properties"]["states"] != states or len(data["vectors"]) != 531:
            raise ValueError(f"incomplete {version} fluid observations")
        if not 0 < data["properties"]["barriers"] < states:
            raise ValueError(f"invalid {version} block tag or motion predicate")
        paths = {p["name"]: p["ticks"] for p in data["paths"]}
        if len(paths) != 50 or sum(map(len, paths.values())) != 694 or len(data["saves"]) != 2:
            raise ValueError(f"incomplete {version} item trajectories")
        if len(data["properties"]["falling"]) != 24 or paths["WATER/shallow/0.003"][0][0][0] != -0.5:
            raise ValueError(f"unexpected {version} falling states or shallow threshold")
        if paths["WATER/shallow/0.0032"][0][0][0] <= -0.5:
            raise ValueError(f"missing {version} shallow current")
        data["saves"] = [reader(bytes.fromhex(s)).root() for s in data["saves"]]
        print(version, data["properties"], "ticks", sum(len(p["ticks"]) for p in data["paths"]))
        result[version] = {"jar_sha256": digest, **data}
    left, right = result["26.2"], result["26.3"]
    differences = [a["name"] for a, b in zip(left["paths"], right["paths"], strict=True) if a["ticks"] != b["ticks"]]
    if differences != ["WATER/wall", "LAVA/wall"] or left["saves"] != right["saves"]:
        raise ValueError(f"unexpected differences between versions: {differences}")
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":"), allow_nan=False) + "\n").encode()
    with args.output.open("xb") as output:
        output.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
