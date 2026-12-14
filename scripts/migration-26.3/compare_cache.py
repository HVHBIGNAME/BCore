"""Build HEAD once and alternate frozen generation workloads against a checked candidate."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import zipfile

import build_check

ROOT = build_check.ROOT
provenance = build_check.provenance
prepare = build_check.prepare


def run(command, output, name, env, timeout=1200):
    with (output / f"{name}.log").open("xb") as log:
        result = subprocess.run(command, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=timeout)
    provenance.write_json(output / f"{name}.command.json", {"command": command, "exit_code": result.returncode})
    result.check_returncode()


def extract_baseline(output, revision):
    archive = output / "baseline-source.zip"
    subprocess.run(["git", "archive", "--format=zip", f"--output={archive}", revision,
                    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "crates"], cwd=ROOT, check=True)
    source = output / "source"
    source.mkdir()
    files = {}
    with zipfile.ZipFile(archive) as packed:
        for entry in packed.infolist():
            if entry.is_dir():
                continue
            path = source / prepare.native.member_path(entry.filename)
            data = packed.read(entry)
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("xb") as stream:
                stream.write(data)
            files[entry.filename] = hashlib.sha256(data).hexdigest()
    benchmark = "crates/bcore-worldgen/examples/generation_bench.rs"
    if benchmark in files:
        raise ValueError("baseline already contains the new benchmark; select its pre-change revision")
    files[benchmark] = provenance.freeze_copy(ROOT / benchmark, source / benchmark)
    provenance.write_json(output / "baseline-source-manifest.json", files)
    return source, files


def signature(result):
    return [{"chunks": [(row["chunk"], row["sha256"], row["complete"]) for row in sample["chunks"]],
             "retained_sha256": sample["retained_sha256"]} for sample in result["samples"]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--baseline", default="ae3ac7795339976ce7dfcd2df2d2edfea7227eda")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists() or output.parent != ROOT / "target":
        parser.error("output must be an absent direct child of target/")
    if os.environ.get("CARGO_TARGET_DIR") != str(ROOT / "target/build"):
        parser.error("run through the shared queue")
    candidate = args.candidate.resolve()
    receipt = json.loads((candidate / "results.json").read_bytes())
    if receipt.get("status") != "pass":
        raise ValueError("candidate gate did not pass")
    candidate_exe = candidate / "generation_bench.exe"
    expected = receipt["binaries"]["generation_bench.exe"]
    if provenance.sha(candidate_exe) != expected:
        raise ValueError("candidate binary changed")
    before, private = provenance.source_hashes(ROOT), prepare.private_inputs()
    output.mkdir()
    shutil.copyfile(__file__, output / "compare_cache.py")
    env, policy = provenance.controlled_environment()
    result = {"status": "running", "baseline": args.baseline, "environment": policy, "runs": []}
    try:
        source, files = extract_baseline(output, args.baseline)
        run(["cargo", "build", "--manifest-path", str(source / "Cargo.toml"), "-p", "bcore-worldgen",
             "--example", "generation_bench", "--release", "--locked", "-j", "1"], output, "baseline-build", env)
        baseline_exe = output / "baseline.exe"
        result["baseline_executable_sha256"] = provenance.freeze_copy(ROOT / "target/build/release/examples/generation_bench.exe", baseline_exe)
        result["candidate_executable_sha256"] = expected
        workload = output / "request.json"
        provenance.write_json(workload, {"seed": "846692123413862008", "chunks": [[11, 9], [12, 9], [12, 10], [11, 10], [10, 10], [10, 9]], "warmup": 1, "measured": 1})
        pairs = []
        for repeat in range(10):
            rows = {}
            order = [("baseline", baseline_exe), ("candidate", candidate_exe)]
            if repeat % 2:
                order.reverse()
            for label, executable in order:
                name = f"{repeat:02d}-{label}"
                run([str(executable), str(workload)], output, name, env)
                lines = (output / f"{name}.log").read_text(encoding="utf-8").splitlines()
                values = [json.loads(line.split("=", 1)[1]) for line in lines if line.startswith("GENERATION_BENCHMARK=")]
                if len(values) != 1:
                    raise ValueError("missing benchmark record")
                value = values[0]
                seconds = sum(chunk["seconds"] for sample in value["samples"] for chunk in sample["chunks"])
                rows[label] = {"seconds": seconds, "result": value}
                result["runs"].append({"repeat": repeat, "label": label, **rows[label]})
            if signature(rows["baseline"]["result"]) != signature(rows["candidate"]["result"]):
                raise ValueError(f"ordered generated or retained output mismatch in pair {repeat}")
            pairs.append(rows["baseline"]["seconds"] / rows["candidate"]["seconds"])
            print(f"pair {repeat}: baseline/candidate={pairs[-1]:.6f}", flush=True)
        provenance.verify_files(source, files)
        if provenance.source_hashes(ROOT) != before or prepare.private_inputs() != private:
            raise ValueError("working source or private input changed")
        if provenance.sha(candidate_exe) != expected:
            raise ValueError("candidate binary changed during comparison")
        result.update(status="pass", exact_output_pairs=len(pairs), ratios=pairs,
                      median_ratio=statistics.median(pairs), improved_pairs=sum(ratio > 1 for ratio in pairs),
                      inputs_unchanged=True, baseline_source_archive_sha256=provenance.sha(output / "baseline-source.zip"))
    except Exception as error:
        result.update(status="fail", error=f"{type(error).__name__}: {error}")
        raise
    finally:
        provenance.write_json(output / "results.json", result)
        print(json.dumps({k: v for k, v in result.items() if k != "runs"}, indent=2), flush=True)


if __name__ == "__main__":
    main()
