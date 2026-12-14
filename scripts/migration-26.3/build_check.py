"""Build/test one frozen working input set, retaining binaries and a compact source archive."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import zipfile

import prepare

ROOT = prepare.ROOT
sys.path.insert(0, str(ROOT / "scripts/benchmarks"))
import provenance


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists() or output.parent != ROOT / "target":
        parser.error("output must be an absent direct child of target/")
    if os.environ.get("CARGO_TARGET_DIR") != str(ROOT / "target/build"):
        parser.error("run through the shared queue")
    output.mkdir()
    shutil.copyfile(__file__, output / "build_check.py")
    sources, private = provenance.source_hashes(ROOT), prepare.private_inputs()
    provenance.write_json(output / "inputs.json", {"sources": sources, "private": private})
    result = {"status": "running", "commands": [], "source_count": len(sources), "private_count": len(private)}
    env, policy = provenance.controlled_environment()
    result["environment"] = policy
    commands = [
        ("format", ["cargo", "fmt", "--all", "--", "--check"]),
        ("workspace", ["cargo", "test", "--workspace", "--release", "--locked", "-j", "1", "--", "--test-threads=2"]),
        ("server", ["cargo", "build", "-p", "bcore", "--release", "--locked", "-j", "1"]),
        ("benchmark", ["cargo", "build", "-p", "bcore-worldgen", "--example", "generation_bench", "--release", "--locked", "-j", "1"]),
    ]
    try:
        for name, command in commands:
            with (output / f"{name}.log").open("xb") as log:
                completed = subprocess.run(command, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=3600)
            result["commands"].append({"name": name, "command": command, "exit_code": completed.returncode})
            completed.check_returncode()
        summaries = re.findall(r"test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;",
                               (output / "workspace.log").read_text(encoding="utf-8"))
        if not summaries:
            raise ValueError("no workspace test counts")
        result["tests"] = {"passed": sum(int(p) for p, _, _ in summaries),
                           "failed": sum(int(f) for _, f, _ in summaries),
                           "ignored": sum(int(i) for _, _, i in summaries), "suites": len(summaries)}
        if provenance.source_hashes(ROOT) != sources or prepare.private_inputs() != private:
            raise ValueError("source or private inputs changed during validation")
        result["binaries"] = {}
        for name, source in {"bcore.exe": ROOT / "target/build/release/bcore.exe",
                             "generation_bench.exe": ROOT / "target/build/release/examples/generation_bench.exe"}.items():
            result["binaries"][name] = provenance.freeze_copy(source, output / name)
        with zipfile.ZipFile(output / "source.zip", "x", compression=zipfile.ZIP_DEFLATED) as archive:
            for name, expected in sources.items():
                if provenance.sha(ROOT / name) != expected:
                    raise ValueError(f"source changed while archiving: {name}")
                archive.write(ROOT / name, name)
        result.update(status="pass", inputs_unchanged=True, source_archive_sha256=provenance.sha(output / "source.zip"))
    except Exception as error:
        result.update(status="fail", error=f"{type(error).__name__}: {error}")
        raise
    finally:
        provenance.write_json(output / "results.json", result)
        print(json.dumps(result, indent=2), flush=True)


if __name__ == "__main__":
    main()
