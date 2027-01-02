"""Compare native weather commands, ticks and packet sequences in two JVMs per release."""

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

    result = {"schema": "bcore.weather.v1", "repeat_matches": True}
    for version in ("26.2", "26.3"):
        digest, data = capture(args.preparation, version, "WeatherReference")
        packets = data.pop("packets")
        if not packets or len(data["ticks"]) != 300 or len(data["commands"]) != 45:
            raise ValueError(f"incomplete {version} weather observations")
        for suffix, outcome, messages, before, after in data["commands"]:
            if isinstance(outcome, int):
                if len(messages) != 1:
                    raise ValueError(f"{version} missing success for weather {suffix}")
            elif messages or before != after:
                raise ValueError(f"{version} failed command changed weather: {suffix}")
        result[version] = {"jar_sha256": digest, "packets": packets}
        if result.setdefault("rules", data) != data:
            changed = [key for key in data if result["rules"].get(key) != data[key]]
            raise ValueError(f"weather observations differ between releases: {changed}")
        # Protocol IDs can change between releases. Compare every ordered body.
        if version == "26.3":

            def bodies(rows):
                return {
                    tick: [body for _, body in batch] for tick, batch in rows.items()
                }

            if bodies(result["26.2"]["packets"]) != bodies(packets):
                raise ValueError("weather packet sequences differ between releases")

    with args.output.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(result, out, sort_keys=True, separators=(",", ":"), allow_nan=False)
        out.write("\n")


if __name__ == "__main__":
    main()
