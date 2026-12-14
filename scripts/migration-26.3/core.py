"""Capture native registry order and datagen reports from a verified release."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

import prepare

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
import restore_native_environment as native


def execute(command, output, name, timeout=600):
    with (output / f"{name}.log").open("xb") as log:
        completed = subprocess.run(command, cwd=output, stdout=log, stderr=subprocess.STDOUT, timeout=timeout)
    native.write_json(output / f"{name}.command.json", {"command": command, "exit_code": completed.returncode})
    completed.check_returncode()


def environment(preparation, version):
    prepared = json.loads(preparation.read_bytes())
    if prepared.get("status") != "pass":
        raise ValueError("release preparation did not pass")
    release = prepared["releases"][version]
    identity = release["identity"]
    if identity["name"] != version or (identity["protocol_version"], identity["world_version"],
                                       release["jar"]["sha256"]) != prepare.RELEASES[version]:
        raise ValueError("release protocol/data/JAR pin differs")
    for row in [release["jar"], *release["libraries"].values()]:
        path = (ROOT / row["path"]).resolve()
        if not path.is_relative_to(ROOT / "target") or native.digest(path) != row["sha256"]:
            raise ValueError(f"prepared artifact changed: {row['path']}")
    for name, digest in prepared["java"]["files_sha256"].items():
        if native.digest(ROOT / name) != digest:
            raise ValueError(f"prepared Java file changed: {name}")
    return release, Path(prepared["java"]["java_path"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--version", choices=("26.2", "26.3"), default="26.3")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists() or output.parent != ROOT / "target":
        parser.error("output must be an absent direct child of target/")
    if os.environ.get("CARGO_TARGET_DIR") != str(ROOT / "target/build"):
        parser.error("run through scripts/run_generation_check.py")
    release, java = environment(args.preparation, args.version)
    javac = shutil.which("javac")
    if javac is None:
        parser.error("javac is required")
    output.mkdir()
    shutil.copyfile(__file__, output / "core.py")
    sources = [ROOT / "scripts/TreeReference.java",
               ROOT / ("scripts/migration-26.3/NativeWorldgenRegistries.java" if args.version == "26.3"
                       else "scripts/NativeWorldgenRegistries.java"),
               ROOT / "scripts/migration-26.2/RegistryReference.java"]
    build = output / "classes"
    build.mkdir()
    for source in sources:
        shutil.copyfile(source, output / source.name)
    result = {"schema": "bcore.native-core.v1", "status": "running", "target": release["identity"],
              "jar_sha256": release["jar"]["sha256"], "preparation_sha256": native.digest(args.preparation),
              "sources_sha256": {p.name: native.digest(p) for p in sources}}
    try:
        execute([str(java), "-version"], output, "java-version")
        execute([javac, "--release", "21", "-d", str(build), *[str(output / p.name) for p in sources]], output, "compile")
        classpath = os.pathsep.join(map(str, [build, ROOT / release["jar"]["path"],
                                              *[ROOT / row["path"] for row in release["libraries"].values()]]))
        base = [str(java), "-Xmx1G", "-XX:ActiveProcessorCount=2", "-cp", classpath]
        execute([*base, "RegistryReference"], output, "registry")
        marker = "MIGRATION_REFERENCE="
        records = [line.split(marker, 1)[1] for line in (output / "registry.log").read_text(encoding="utf-8").splitlines() if marker in line]
        if len(records) != 1:
            raise ValueError("expected one native registry record")
        capture = json.loads(records[0])
        capture.update(minecraft=args.version, protocol=release["identity"]["protocol_version"],
                       jar_sha256=release["jar"]["sha256"])
        native.write_json(output / "registries.json", capture)
        execute([*base, "net.minecraft.data.Main", "--reports", "--output", str(output / "datagen")], output, "datagen")
        result.update(status="pass", states=len(capture["states"]),
                      registries={k: len(v) for k, v in capture["registries"].items()},
                      capture_sha256=native.digest(output / "registries.json"),
                      reports_sha256={p.relative_to(output).as_posix(): native.digest(p)
                                      for p in sorted((output / "datagen").rglob("*")) if p.is_file()})
        environment(args.preparation, args.version)
    except Exception as error:
        result.update(status="fail", error=f"{type(error).__name__}: {error}")
        raise
    finally:
        native.write_json(output / "results.json", result)
        print(json.dumps({k: v for k, v in result.items() if k != "reports_sha256"}, indent=2), flush=True)


if __name__ == "__main__":
    main()
