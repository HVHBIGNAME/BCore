"""Authenticate 26.3 and its baseline, sharing installed library bytes by digest."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
import restore_native_environment as native

RELEASES = {
    "26.2": (776, 4903, "183c0499c5f855570ee487dd38e141a53f0121f83a0b07a3bac2d8b6698823e8"),
    "26.3": (777, 5023, "a362163eec5d1612d520772bc16e5b39c09e3b234fdc045f56bf544284ee8ae6"),
}


def private_inputs():
    paths = [ROOT / "ops.json"]
    for name in ("world", "world-26.2", "world-26.3"):
        directory = ROOT / name
        if directory.exists():
            paths.extend(p for p in directory.rglob("*") if p.is_file())
    return {p.relative_to(ROOT).as_posix(): native.digest(p)
            for p in sorted(paths) if p.is_file()}


def install_release(output, manifest, version):
    directory = output / version
    directory.mkdir()
    entries = [row for row in manifest["versions"] if row["id"] == version]
    if len(entries) != 1 or entries[0]["type"] != "release":
        raise ValueError(f"expected one official {version} release")
    entry = entries[0]
    metadata_path = directory / "version.json"
    native.download(entry["url"], metadata_path, expected={"sha1": entry["sha1"]})
    metadata = json.loads(metadata_path.read_bytes())
    if (metadata["id"], metadata["type"], metadata["javaVersion"]["majorVersion"]) != (version, "release", 25):
        raise ValueError(f"unexpected version or Java requirement for {version}")
    server = metadata["downloads"]["server"]
    bundle = directory / "server-bundle.jar"
    transfer = native.download(server["url"], bundle, expected={"sha1": server["sha1"]}, size=server["size"])
    libraries = {}
    with zipfile.ZipFile(bundle) as archive:
        versions = native.manifest_rows(archive.read("META-INF/versions.list"))
        if len(versions) != 1 or versions[0][1:] != (version, f"{version}/server-{version}.jar"):
            raise ValueError("inner-server manifest identity differs")
        digest, _, name = versions[0]
        jar = ROOT / "target/native" / version / "server.jar"
        native.install_member(archive, f"META-INF/versions/{name}", jar, digest)
        for digest, coordinate, name in native.manifest_rows(archive.read("META-INF/libraries.list")):
            destination = ROOT / "target/native/libraries" / f"{digest}.jar"
            native.install_member(archive, f"META-INF/libraries/{name}", destination, digest)
            libraries[coordinate] = {"path": destination.relative_to(ROOT).as_posix(), "sha256": digest}
    with zipfile.ZipFile(jar) as archive:
        identity = json.loads(archive.read("version.json"))
    if identity["name"] != version or identity["java_version"] != 25:
        raise ValueError("inner-server version identity differs")
    digest = native.digest(jar)
    if (identity["protocol_version"], identity["world_version"], digest) != RELEASES[version]:
        raise ValueError(f"{version} differs from its authenticated protocol/data/JAR pin")
    return {"identity": identity, "manifest_entry": entry, "metadata_sha256": native.digest(metadata_path),
            "bundle": transfer, "jar": {"path": jar.relative_to(ROOT).as_posix(), "sha256": digest},
            "libraries": libraries}


def compare_jars(before, after):
    def inventory(path):
        with zipfile.ZipFile(path) as archive:
            return {name: hashlib.sha256(archive.read(name)).hexdigest()
                    for name in sorted(archive.namelist()) if not name.endswith("/")}
    old, new = inventory(before), inventory(after)
    added, removed = sorted(new.keys() - old.keys()), sorted(old.keys() - new.keys())
    changed = [name for name in sorted(old.keys() & new.keys()) if old[name] != new[name]]
    return {"added": added, "removed": removed, "changed": changed,
            "unchanged_count": len(old.keys() & new.keys()) - len(changed),
            "changed_worldgen_resources": [name for name in changed if name.startswith("data/minecraft/worldgen/")],
            "changed_categories": dict(Counter("/".join(name.split("/")[:4]) for name in changed)),
            "before_sha256": old, "after_sha256": new}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--restore-java", action="store_true")
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists() or output.parent != ROOT / "target":
        parser.error("output must be an absent direct child of target/")
    if os.environ.get("CARGO_TARGET_DIR") != str(ROOT / "target/build"):
        parser.error("run through scripts/run_generation_check.py")
    output.mkdir()
    shutil.copyfile(__file__, output / "prepare.py")
    shutil.copyfile(native.__file__, output / "restore_native_environment.py")
    before = private_inputs()
    native.write_json(output / "private-inputs.json", before)
    result = {"schema": "bcore.release-preparation.v1", "status": "running", "releases": {}}
    try:
        native.download(native.VERSION_MANIFEST, output / "version-manifest.json")
        manifest = json.loads((output / "version-manifest.json").read_bytes())
        for version in ("26.2", "26.3"):
            result["releases"][version] = install_release(output, manifest, version)
        differences = compare_jars(*(ROOT / result["releases"][v]["jar"]["path"] for v in ("26.2", "26.3")))
        native.write_json(output / "artifact-differences.json", differences)
        result["differences_sha256"] = native.digest(output / "artifact-differences.json")
        if args.restore_java:
            result["java"] = native.restore_java(output)
        if private_inputs() != before:
            raise ValueError("world/operator inputs changed during preparation")
        result.update(status="pass", private_inputs_unchanged=True, private_file_count=len(before))
    except Exception as error:
        result.update(status="fail", error=f"{type(error).__name__}: {error}")
        raise
    finally:
        native.write_json(output / "results.json", result)
        print(json.dumps({"status": result["status"], "output": str(output),
                          "targets": {v: row["identity"] for v, row in result["releases"].items()}}, indent=2), flush=True)


if __name__ == "__main__":
    main()
