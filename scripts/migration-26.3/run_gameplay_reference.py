"""Capture comparable gameplay codecs, particle IDs and dry mining data for 776/777."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile

import core

ROOT = core.ROOT
DATA = ROOT / "crates/bcore-protocol/data"
SCRIPTS = ROOT / "scripts"


def mining_blocks() -> list[str]:
    names = {"grass_block", "podzol", "mycelium"}
    for fixture, key in [("block_actions", "stateless_full_cube_block_items"),
                         ("pillar_placement", "axis_full_cube_block_items")]:
        data = json.loads((DATA / f"{fixture}_26_2.json").read_bytes())
        names.update(row["block"].removeprefix("minecraft:") for row in data[key])
    return sorted(names)


def drop(jar: zipfile.ZipFile, version: str, name: str, requires_tool: bool) -> str | None:
    """Only project loot that can be resolved exactly for an unenchanted hand."""
    if requires_tool:
        return ""
    pools = json.loads(jar.read(f"data/minecraft/loot_table/blocks/{name}.json")).get("pools")
    if version == "26.2":
        survives = {"conditions": [{"condition": "minecraft:survives_explosion"}]}
        silk = {"conditions": [{"condition": "minecraft:match_tool", "predicate": {"predicates": {
            "minecraft:enchantments": [{"enchantments": "minecraft:silk_touch", "levels": {"min": 1}}]}}}]}
    else:
        survives = {"condition": {"type": "minecraft:survives_explosion"}}
        silk = {"condition": "minecraft:tool/can_silk_touch"}
    own = {"type": "minecraft:item", "name": "minecraft:" + name}
    if pools == [{"rolls": 1, "entries": [own], **survives}]:
        return name
    dirt = {"type": "minecraft:item", "name": "minecraft:dirt", **survives}
    if pools == [{"rolls": 1, "entries": [{"type": "minecraft:alternatives",
                                           "children": [{**own, **silk}, dirt]}]}]:
        return "dirt"
    return None


def capture(args, version: str) -> dict:
    release, java = core.environment(args.preparation, version)
    jar = ROOT / release["jar"]["path"]
    sources = [SCRIPTS / "TreeReference.java",
               SCRIPTS / ("migration-26.3" if version == "26.3" else "") / "NativeWorldgenRegistries.java",
               SCRIPTS / "migration-26.2/ProtocolSchema.java",
               SCRIPTS / "migration-26.2/BlockActionReference.java",
               SCRIPTS / "migration-26.3/GameplayReference.java"]
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="gameplay-") as temporary:
        build = Path(temporary)
        (build / "blocks.txt").write_text("\n".join(mining_blocks()), encoding="utf-8")
        subprocess.run([os.environ.get("JAVAC", "javac"), "--release", "21", "-d", build, *sources],
                       cwd=build, check=True)
        cp = os.pathsep.join(map(str, [build, jar, *[ROOT / lib["path"] for lib in release["libraries"].values()]]))
        previous = None
        for _ in range(2):
            job = subprocess.run([java, "-Xmx1G", "-XX:ActiveProcessorCount=2", "-cp", cp,
                                  "GameplayReference", "blocks.txt", version], cwd=build, text=True,
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=180)
            records = [line.split("GAMEPLAY=", 1)[1] for line in job.stdout.splitlines() if "GAMEPLAY=" in line]
            if job.returncode or len(records) != 1:
                raise RuntimeError(job.stdout[-3000:])
            data = json.loads(records[0])
            if previous is not None and data != previous:
                raise ValueError(f"{version} gameplay captures differ")
            previous = data
    result = {}
    with zipfile.ZipFile(jar) as archive:
        for name, (speed, tool) in data["mining"].items():
            if speed < 0:
                continue
            item = drop(archive, version, name, tool)
            if item is not None:
                result[name] = {"hardness": speed, "requires_tool": tool, "drop": item}
    data["mining"] = result
    data["jar_sha256"] = release["jar"]["sha256"]
    data["protocol"] = release["identity"]["protocol_version"]
    print(f"{version}: two matching native runs; {len(data['packets'])} packets, "
          f"{len(data['particle_keys'])} particles, {len(result)} mining rules")
    return data


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.resolve().parent != ROOT / "target" or args.output.exists():
        parser.error("use a new output directory directly under target/")
    before, after = (capture(args, version) for version in ("26.2", "26.3"))
    identity = {"jar_sha256_26_2": before["jar_sha256"], "jar_sha256_26_3": after["jar_sha256"]}
    args.output.mkdir()
    for key in ("mining", "max_slot_count", "item_lifetime"):
        if before[key] != after[key]:
            raise ValueError(f"{key} differs between releases; a shared table is invalid")
    files = {
        "mining_26_3": {**identity, "rules": after["mining"]},
        "particles_26_3": {**identity, "keys_26_2": before["particle_keys"], "keys_26_3": after["particle_keys"]},
        "gameplay_packets_26_3": {**identity, "max_slot_count": after["max_slot_count"],
                                  "item_lifetime": after["item_lifetime"], "repeat_matches": True,
                                  "packets_26_2": before["packets"], "packets_26_3": after["packets"]},
    }
    for name, record in files.items():
        payload = (json.dumps(record, sort_keys=True, indent=2) + "\n").encode()
        (args.output / (name + ".json")).write_bytes(payload)
        print(name, hashlib.sha256(payload).hexdigest())


if __name__ == "__main__":
    main()
