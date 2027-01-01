"""Verify poplar placements, full collision, mining rules and hand drops on 777."""
import argparse
import json
from pathlib import Path
import zipfile

from run_gameplay_reference import drop
from run_survival_reference import ROOT, capture, core


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    digest, data = capture(args.preparation, "26.3", "PoplarReference")
    release, _ = core.environment(args.preparation, "26.3")
    if len(data["rules"]) != 5 or len(data["packets"]) != 30:
        raise ValueError("incomplete poplar coverage")
    with zipfile.ZipFile(ROOT / release["jar"]["path"]) as archive:
        for name, row in data["rules"].items():
            faces, states, hardness, tools = zip(*row.pop("placements"))
            if faces != ("down", "up", "north", "south", "west", "east") or len(set(hardness)) != 1:
                raise ValueError(f"unexpected placements: {name}")
            if any(tools) or drop(archive, "26.3", name, False) != name:
                raise ValueError(f"unexpected hand drop: {name}")
            row.update(states=states, hardness=hardness[0], drop=name)
    data.update(minecraft="26.3", protocol=777, jar_sha256=digest, repeat_matches=True)
    with args.output.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(data, out, sort_keys=True, indent=2)
        out.write("\n")


if __name__ == "__main__":
    main()
