"""Compare the game rule registry, command dispatcher and gameplay in two JVMs per release."""

import argparse
import json
import runpy
from pathlib import Path

from run_survival_reference import ROOT, capture


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output file directly under target/")
    result = {"schema": "bcore.game-rules.v1", "repeat_matches": True}
    helpers = runpy.run_path(str(ROOT / "scripts/jigsaw-reference/capture.py"))

    def decode_tags(data: dict) -> None:
        # Compound order varies by JVM. Preserve all field names and NBT types.
        for key, raw in data["saved"].items():
            data["saved"][key] = helpers["NbtReader"](bytes.fromhex(raw)).root()

    for version in ("26.2", "26.3"):
        digest, data = capture(
            args.preparation, version, "GameRuleReference", normalize=decode_tags
        )
        if len(data["catalog"]) != 58 or len(data["dispatcher"]["children"]) != 116:
            raise ValueError(f"incomplete {version} game rule registry")
        sizes = {
            "damage": 16,
            "deaths": 8,
            "hunger": 112,
            "clocks": 6,
            "block_drops": 4,
            "chests": 4,
            "death_messages": 4,
            "packets": 38,
            "saved": 2,
        }
        if any(len(data[key]) != count for key, count in sizes.items()):
            raise ValueError(f"incomplete {version} player observations")
        result[version] = {
            "jar_sha256": digest,
            "commands": data["dispatcher"].pop("commands"),
            "packets": data.pop("packets"),
        }
        if result.setdefault("rules", data) != data:
            raise ValueError("game rule observations differ between releases")
    with args.output.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(result, out, sort_keys=True, separators=(",", ":"), allow_nan=False)
        out.write("\n")


if __name__ == "__main__":
    main()
