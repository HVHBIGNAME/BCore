"""Remove only this session's rebuildable Cargo/snapshot files after verifying retained artifacts."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import zipfile

import build_check

ROOT = build_check.ROOT
provenance = build_check.provenance
prepare = build_check.prepare


def inventory(directory):
    paths = []
    if directory.is_symlink():
        raise ValueError(f"refusing symlink directory: {directory}")
    for parent, dirs, names in os.walk(directory, followlinks=False):
        for name in [*dirs, *names]:
            path = Path(parent) / name
            attributes = getattr(path.lstat(), "st_file_attributes", 0)
            if path.is_symlink() or attributes & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0):
                raise ValueError(f"refusing linked cleanup path: {path}")
        paths.extend(Path(parent) / name for name in names)
    return paths


def remove_readonly(function, path, exc):
    if not isinstance(exc[1], PermissionError):
        raise exc[1]
    os.chmod(path, stat.S_IWRITE)
    function(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--comparison", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if os.environ.get("CARGO_TARGET_DIR") != str(ROOT / "target/build"):
        parser.error("run through the shared queue, after all builds")
    if args.output.exists() or args.output.resolve().parent != ROOT / "target":
        parser.error("output must be an absent file directly under target/")
    candidate, comparison = args.candidate.resolve(), args.comparison.resolve()
    if any(p.parent != ROOT / "target" or p.is_symlink() for p in (candidate, comparison)):
        parser.error("artifact directories must be direct children of target/")
    gate = json.loads((candidate / "results.json").read_bytes())
    bench = json.loads((comparison / "results.json").read_bytes())
    if gate.get("status") != "pass" or bench.get("status") != "pass":
        raise ValueError("build and comparison must complete successfully before cleanup")
    for name, digest in gate["binaries"].items():
        if provenance.sha(candidate / name) != digest:
            raise ValueError(f"retained binary differs: {name}")
    if provenance.sha(candidate / "source.zip") != gate["source_archive_sha256"]:
        raise ValueError("candidate source archive changed")
    if provenance.sha(comparison / "baseline.exe") != bench["baseline_executable_sha256"]:
        raise ValueError("baseline binary changed")
    source = comparison / "source"
    files = json.loads((comparison / "baseline-source-manifest.json").read_bytes())
    provenance.verify_files(source, files)
    if {p.relative_to(source).as_posix() for p in inventory(source)} != set(files):
        raise ValueError("baseline source directory has unarchived files")
    with zipfile.ZipFile(comparison / "baseline-source.zip") as archive:
        for name, digest in files.items():
            if name == "crates/bcore-worldgen/examples/generation_bench.rs":
                # The overlay benchmark is retained in the candidate archive.
                with zipfile.ZipFile(candidate / "source.zip") as current:
                    data = current.read(name)
            else:
                data = archive.read(name)
            if hashlib.sha256(data).hexdigest() != digest:
                raise ValueError(f"source archive differs: {name}")
    before, private = provenance.source_hashes(ROOT), prepare.private_inputs()
    protected = {p.relative_to(ROOT).as_posix(): provenance.sha(p)
                 for root in (candidate, comparison, ROOT / "target/native", ROOT / "target/jre25")
                 for p in root.rglob("*") if p.is_file() and not p.is_relative_to(source)}
    deleted = []
    for directory in (ROOT / "target/build", source):
        paths = inventory(directory)
        deleted.append({"path": directory.relative_to(ROOT).as_posix(), "files": len(paths),
                        "bytes": sum(p.stat().st_size for p in paths)})
        shutil.rmtree(directory, onerror=remove_readonly)
    provenance.verify_files(ROOT, protected)
    if provenance.source_hashes(ROOT) != before or prepare.private_inputs() != private:
        raise ValueError("source or private inputs changed during cleanup")
    result = {"status": "pass", "deleted": deleted, "preserved_files": len(protected),
              "private_files": len(private), "inputs_unchanged": True,
              "freed_bytes": sum(row["bytes"] for row in deleted)}
    provenance.write_json(args.output, result)
    print(json.dumps(result, indent=2), flush=True)


if __name__ == "__main__":
    main()
