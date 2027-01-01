"""Collect both packet directions for decorated pots, bundles and container slots."""
from __future__ import annotations

import argparse
import hashlib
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
    result = {"schema": "bcore.nested-item.v1", "repeat_matches": True}
    for version, count in (("26.2", 36), ("26.3", 70)):
        digest, data = capture(args.preparation, version, "NestedItemReference")
        packets = data["packets"]
        if len(packets) != count:
            raise ValueError(f"unexpected {version} packet count: {len(packets)}")
        # Creative packets separately length-prefix each outer added component.
        for key, row in packets.items():
            name, direction = key.rsplit("/", 1)
            if direction == "creative" and (not row[2].startswith("0024")
                                            or len(row[2]) <= 4 + len(packets[name + "/cursor"][2])):
                raise ValueError(f"{version} {key}: missing creative component framing")
        result[version] = {"jar_sha256": digest, "packets": packets}
    payload = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    with args.output.open("xb") as out:
        out.write(payload)
    print("bytes", len(payload), "sha256", hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
