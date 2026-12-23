"""Cross-check native reports and stage 26.3 data without relabelling 26.2 fixtures."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import zipfile

import core

ROOT = core.ROOT
native = core.native


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False).encode("utf-8")


def compact(path, value):
    with path.open("xb") as stream:
        stream.write(canonical(value) + b"\n")


def state_key(row):
    return row["name"], tuple(sorted(row["properties"].items()))


def mapping(before, after):
    if [row["id"] for row in before] != list(range(len(before))):
        raise ValueError("non-contiguous baseline state IDs")
    if [row["id"] for row in after] != list(range(len(after))):
        raise ValueError("non-contiguous target state IDs")
    targets = {state_key(row): row["id"] for row in after}
    if len(targets) != len(after):
        raise ValueError("duplicate state identity")
    return {str(row["id"]): targets.get(state_key(row)) for row in before}


def checked_capture(directory, release):
    result = json.loads((directory / "results.json").read_bytes())
    if result["status"] != "pass" or result["jar_sha256"] != release["jar"]["sha256"]:
        raise ValueError("native capture did not pass or used another JAR")
    if native.digest(directory / "registries.json") != result["capture_sha256"]:
        raise ValueError("native registry capture changed")
    for name, digest in result["reports_sha256"].items():
        path = (directory / name).resolve()
        if not path.is_relative_to(directory.resolve()) or native.digest(path) != digest:
            raise ValueError(f"datagen report changed: {name}")
    capture = json.loads((directory / "registries.json").read_bytes())
    if (capture["minecraft"], capture["protocol"], capture["jar_sha256"]) != (
            release["identity"]["name"], release["identity"]["protocol_version"], release["jar"]["sha256"]):
        raise ValueError("registry capture target identity differs")
    states = capture["states"]
    if [row["id"] for row in states] != list(range(len(states))):
        raise ValueError("non-contiguous state IDs")
    blocks = json.loads((directory / "datagen/reports/blocks.json").read_bytes())
    report = {row["id"]: (name, tuple(sorted(row.get("properties", {}).items())))
              for name, block in blocks.items() for row in block["states"]}
    if report != {row["id"]: state_key(row) for row in states}:
        raise ValueError("independent datagen and registry state identities disagree")
    for key, rows in capture["registries"].items():
        if [row["id"] for row in rows] != list(range(len(rows))):
            raise ValueError(f"non-contiguous registry {key}")
    return capture


def identifier(name):
    value = re.sub(r"[^A-Za-z0-9_]", "_", name.removeprefix("minecraft:")).upper()
    if not value or value[0].isdigit():
        raise ValueError(f"invalid registry identifier {name}")
    return value


def rust_source(identity, fingerprint, remap):
    source = (ROOT / "crates/bcore-registry/src/generated.rs").read_text(encoding="utf-8")
    block_source = source.split("pub mod block_state {", 1)[1].split("\n}", 1)[0]
    constants = {}
    for name, old in re.findall(r"pub const (\w+): u32 = (\d+);", block_source):
        if remap[old] is None:
            raise ValueError(f"current constant {name} has no 26.3 state")
        constants[name] = remap[old]
    for row in identity["states"]:
        if row["default"]:
            constants.setdefault(identifier(row["name"]), row["id"])
    lines = ["// Generated from the authenticated 26.3 native registry; see data/provenance_26_3.json.",
             "pub use bcore_core::version::{DATA_VERSION, MC_VERSION, PROTOCOL_VERSION};",
             f'pub const SERVER_JAR_SHA256: &str = "{identity["jar_sha256"]}";',
             f'pub const BLOCK_STATE_COUNT: usize = {len(identity["states"])};',
             f'pub const BIOME_COUNT: usize = {len(identity["registries"]["BIOME"])};',
             "pub const REGISTRY_FINGERPRINT: [u8; 32] = [" + ", ".join(f"0x{b:02x}" for b in fingerprint) + "];",
             "pub mod block_state {"]
    lines.extend(f"    pub const {key}: u32 = {value};" for key, value in sorted(constants.items()))
    for module, key in (("entity_type", "ENTITY_TYPE"), ("attribute", "ATTRIBUTE"), ("item", "ITEM"),
                        ("block_entity_type", "BLOCK_ENTITY_TYPE"), ("component", "DATA_COMPONENT_TYPE"), ("biome", "BIOME")):
        lines.extend(["}", f"pub mod {module} {{"])
        names = [identifier(row["key"]) for row in identity["registries"][key]]
        if len(set(names)) != len(names):
            raise ValueError(f"Rust identifier collision: {key}")
        lines.extend(f"    pub const {name}: u32 = {row['id']};"
                     for name, row in zip(names, identity["registries"][key], strict=True))
    return "\n".join([*lines, "}", ""])


def resource_changes(before, after):
    with zipfile.ZipFile(before) as left, zipfile.ZipFile(after) as right:
        names = sorted(set(left.namelist()) & set(right.namelist()))
        changed = []
        for name in names:
            if name.startswith("data/") and name.endswith(".json"):
                a, b = left.read(name), right.read(name)
                if a != b and json.loads(a) != json.loads(b):
                    changed.append(name)
        return {"semantic_json_changes": changed,
                "categories": dict(Counter("/".join(p.split("/")[:4]) for p in changed))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists() or output.parent != ROOT / "target":
        parser.error("output must be an absent direct child of target/")
    release, _ = core.environment(args.preparation, "26.3")
    captured = checked_capture(args.core, release)
    version = release["identity"]
    identity = {"minecraft": version["name"], "protocol": version["protocol_version"],
                "data_version": version["world_version"], "jar_sha256": release["jar"]["sha256"],
                "registries": captured["registries"], "states": captured["states"]}
    old_path = ROOT / "crates/bcore-registry/data/registries_26_2.json"
    old = json.loads(old_path.read_bytes())
    remap = mapping(old["states"], identity["states"])
    fingerprint = hashlib.sha256(canonical(identity)).digest()
    rust = rust_source(identity, fingerprint, remap)
    output.mkdir()
    compact(output / "registries_26_3.json", identity)
    compact(output / "state-mapping-26_2-to-26_3.json", remap)
    compact(output / "biome_parameters_26_3.json", {
        "minecraft": version["name"], "protocol": version["protocol_version"],
        "jar_sha256": identity["jar_sha256"], "rows": captured["climate_rows"]})
    assets = {}
    with zipfile.ZipFile(ROOT / release["jar"]["path"]) as archive:
        prefix = "data/minecraft/worldgen/"
        for name in sorted(archive.namelist()):
            if name.startswith(prefix) and name.endswith(".json"):
                relative = name[len(prefix):]
                if relative.split("/", 1)[0] in {
                    "density_function", "noise", "noise_settings",
                    "material_rule", "material_condition",
                }:
                    assets[relative] = json.loads(archive.read(name))
    assets["biome_registry.json"] = [r["key"] for r in identity["registries"]["BIOME"]]
    assets["biome_parameters/overworld.json"] = captured["parameters"]
    assets["worldgen_version.json"] = {k: identity[k] for k in ("minecraft", "protocol", "data_version", "jar_sha256")}
    compact(output / "vanilla_worldgen_26_3.json", assets)
    (output / "generated.rs").write_text(rust, encoding="utf-8", newline="\n")
    changes = resource_changes(ROOT / "target/native/26.2/server.jar", ROOT / release["jar"]["path"])
    compact(output / "resource-changes.json", changes)
    registry_changes = {}
    for key, rows in identity["registries"].items():
        a, b = {r["key"]: r["id"] for r in old["registries"][key]}, {r["key"]: r["id"] for r in rows}
        registry_changes[key] = {"added": sorted(b.keys() - a.keys()), "removed": sorted(a.keys() - b.keys()),
                                 "renumbered": sum(a[k] != b[k] for k in a.keys() & b.keys())}
    result = {"schema": "bcore.registry-projection.v1", "status": "pass", "activation": "staged-not-active",
              **{k: identity[k] for k in ("minecraft", "protocol", "data_version", "jar_sha256")},
              "registry_fingerprint": fingerprint.hex(), "state_count": len(identity["states"]),
              "unmapped_states": [key for key, value in remap.items() if value is None],
              "renumbered_states": sum(int(key) != value for key, value in remap.items() if value is not None),
              "registry_changes": registry_changes, "resource_categories": changes["categories"],
              "baseline_registry_sha256": native.digest(old_path),
              "core_result_sha256": native.digest(args.core / "results.json"),
              "preparation_sha256": native.digest(args.preparation), "generator_sha256": native.digest(Path(__file__)),
              "generated_sha256": {p.name: native.digest(p) for p in sorted(output.iterdir()) if p.is_file()}}
    compact(output / "provenance_26_3.json", result)
    print(json.dumps({k: result[k] for k in ("activation", "state_count", "renumbered_states", "unmapped_states", "registry_changes", "resource_categories")}, indent=2))


if __name__ == "__main__":
    main()
