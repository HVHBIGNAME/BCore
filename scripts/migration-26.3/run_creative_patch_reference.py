"""Capture creative slot packets for the seven persistent chest component codecs."""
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
    chest = ROOT / "crates/bcore-worldgen/tests/data/chest_loot_26_3.json"
    samples = json.loads(chest.read_bytes())["samples"]
    result = {"schema": "bcore.creative-patch.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "CreativePatchReference")
        if data["samples"] != samples or data["packets"].keys() != samples.keys() or len(samples) != 7:
            raise ValueError(f"{version}: unexpected creative samples")
        result[version] = {"jar_sha256": digest, "packets": data["packets"]}
    with args.output.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(result, out, sort_keys=True, indent=2)
        out.write("\n")


if __name__ == "__main__":
    main()
