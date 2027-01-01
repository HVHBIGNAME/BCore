"""Compare native directed throws, death scatter, thrower tags and slot order."""
import argparse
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
    result = {"schema": "bcore.player-drop.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "PlayerDropReference")
        for key, size in {"samples": 420, "deaths": 7, "series": 7, "curse": 6, "saves": 6, "packets": 60}.items():
            if len(data[key]) != size:
                raise ValueError(f"incomplete {version} {key}")
        if any(len(row[1]) != 7 for row in data["deaths"]) or any(len(row[1]) != 6 for row in data["series"]):
            raise ValueError(f"incomplete {version} drop sequence")
        data["saves"] = [reader(bytes.fromhex(raw)).root() for raw in data["saves"]]
        result[version] = {"jar_sha256": digest, "packets": data.pop("packets")}
        if result.setdefault("rules", data) != data:
            raise ValueError(f"player drops differ: {[k for k in data if data[k] != result['rules'][k]]}")
    with args.output.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(result, out, sort_keys=True, separators=(",", ":"), allow_nan=False)
        out.write("\n")


if __name__ == "__main__":
    main()
