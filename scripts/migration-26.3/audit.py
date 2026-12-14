"""Compare two authenticated native captures; IDs alone do not prove wire compatibility."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import zipfile

import core
import project


def packet_changes(before, after):
    changes = []
    for state in sorted(before.keys() | after.keys()):
        a, b = before.get(state, {}), after.get(state, {})
        for direction in sorted(a.keys() | b.keys()):
            old, new = a.get(direction, {}), b.get(direction, {})
            for name in sorted(old.keys() | new.keys()):
                left, right = old.get(name), new.get(name)
                if left != right:
                    changes.append({"state": state, "direction": direction, "packet": name,
                                    "before": left, "after": right})
    return changes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, required=True)
    parser.add_argument("--projection", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.exists() or args.output.resolve().parent != core.ROOT / "target":
        parser.error("output must be an absent file directly under target/")
    captures = {}
    for version, directory in (("26.2", args.before), ("26.3", args.after)):
        release, _ = core.environment(args.preparation, version)
        captured = project.checked_capture(directory, release)
        if version == "26.2":
            published = json.loads((core.ROOT / "crates/bcore-registry/data/registries_26_2.json").read_bytes())
            if any(captured[key] != published[key] for key in ("states", "registries")):
                raise ValueError("published baseline registry differs from fresh native capture")
        captures[version] = {"target": release["identity"], "jar_sha256": release["jar"]["sha256"],
                             "states": len(captured["states"]),
                             "registries": {k: len(v) for k, v in captured["registries"].items()},
                             "result_sha256": core.native.digest(directory / "results.json")}
    projected = json.loads((args.projection / "provenance_26_3.json").read_bytes())
    for name, digest in projected["generated_sha256"].items():
        path = (args.projection / name).resolve()
        if not path.is_relative_to(args.projection.resolve()) or core.native.digest(path) != digest:
            raise ValueError(f"projected input changed: {name}")
    changes = packet_changes(*(json.loads((directory / "datagen/reports/packets.json").read_bytes())
                               for directory in (args.before, args.after)))
    kernel_examples = {}
    for version in ("26.2", "26.3"):
        with zipfile.ZipFile(core.ROOT / f"target/native/{version}/server.jar") as archive:
            kernel_examples[version] = {name: json.loads(archive.read("data/minecraft/worldgen/" + name))
                for name in ("noise/temperature.json", "noise/aquifer_barrier.json",
                             "density_function/overworld/continents.json", "density_function/y.json")}
    result = {"schema": "bcore.migration-audit.v1", "status": "pass", "runtime_26_3_ready": False,
              "baseline_registry_verified": True,
              "captures": captures, "projection_sha256": core.native.digest(args.projection / "provenance_26_3.json"),
              "registry_fingerprint": projected["registry_fingerprint"],
              "renumbered_states": projected["renumbered_states"], "unmapped_states": projected["unmapped_states"],
              "registry_changes": projected["registry_changes"], "packet_id_changes": changes,
              "kernel_resource_examples": kernel_examples,
              "remaining": ["Native 26.3 bootstrap and packet-codec round trips",
                            "26.3 catalog recapture, state bindings and worldgen semantics",
                            "BCC admission and gameplay tests against the new registry",
                            "Frozen executable connection/restart checks on a separate 26.3 world"]}
    core.native.write_json(args.output, result)
    print(json.dumps({"captures": captures, "changed_packet_ids": len(changes),
                      "renumbered_states": result["renumbered_states"], "kernel_examples": kernel_examples,
                      "runtime_26_3_ready": False}, indent=2))


if __name__ == "__main__":
    main()
