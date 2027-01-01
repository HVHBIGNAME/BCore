"""Check creative outside clicks using the real server listener in both releases."""
import argparse
import json
from pathlib import Path

from run_survival_reference import ROOT, capture


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    result = {"schema": "bcore.creative-drop.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "CreativeDropReference")
        if len(data["cases"]) != 90 or len(data["packets"]) != 7:
            raise ValueError(f"incomplete {version} creative drop capture")
        result[version] = {"jar_sha256": digest, "packets": data.pop("packets")}
        if result.setdefault("rules", data) != data:
            raise ValueError("creative drop rules differ")
    with args.output.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(result, out, sort_keys=True, separators=(",", ":"))
        out.write("\n")


if __name__ == "__main__":
    main()
