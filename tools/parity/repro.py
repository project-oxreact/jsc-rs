#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Check the build is locked, dependency-free and repeatable.

This is a bounded reproducibility check, not a bit-for-bit proof across
machines. It verifies:

* `Cargo.lock` contains only the workspace package (no external crates);
* `cargo metadata --locked --offline` succeeds;
* a second `cargo build --locked --offline` with the same profile leaves the
  candidate shell and engine library hashes unchanged;
* the build does not modify `Cargo.toml` or `Cargo.lock`.

Exit status: 0 repeatable, 1 changed artifact, 2 unusable input.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
REPRO_VERSION = "1.0"


def fail(message: str, code: int = 2) -> "NoReturn":
    print(f"repro: {message}", file=sys.stderr)
    raise SystemExit(code)


def sha256(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def run(argv: list[str], cwd: pathlib.Path, timeout: int) -> subprocess.CompletedProcess:
    return subprocess.run(
        argv, cwd=cwd, capture_output=True, text=True, timeout=timeout
    )


def lock_packages(lock: pathlib.Path) -> list[str]:
    names = []
    for line in lock.read_text(encoding="utf-8").splitlines():
        if line.startswith("name = "):
            names.append(line.split("=", 1)[1].strip().strip('"'))
    return names


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", default=str(HERE.parent.parent))
    parser.add_argument("--profile", default="release")
    parser.add_argument("--features", default="--all-features")
    parser.add_argument("--timeout", type=int, default=1800)
    parser.add_argument("--json")
    options = parser.parse_args()

    root = pathlib.Path(options.root).resolve()
    lock = root / "Cargo.lock"
    if not lock.is_file():
        fail(f"Cargo.lock not found under {root}")

    packages = lock_packages(lock)
    external = [name for name in packages if name != "jsc-rs"]
    if external:
        fail("Cargo.lock has external packages: " + ", ".join(external))

    metadata = run(
        ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"],
        root,
        options.timeout,
    )
    if metadata.returncode != 0:
        fail("cargo metadata --locked --offline failed: " + metadata.stderr.strip())

    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
    shell = target / options.profile / "jsc"
    library = target / options.profile / "libjsc_rs.so"
    if not shell.is_file() or not library.is_file():
        fail(
            f"build artifacts missing under {target / options.profile}; build the "
            "selected profile first"
        )
    before = {"shell": sha256(shell), "library": sha256(library)}
    status = run(["git", "status", "--porcelain", "--", "Cargo.toml", "Cargo.lock"], root, 60)
    if status.returncode == 0 and status.stdout.strip():
        fail("Cargo.toml or Cargo.lock is dirty before the rebuild")

    features = [part for part in options.features.split() if part]
    cargo_profile = "dev" if options.profile == "debug" else options.profile
    build = run(
        [
            "cargo",
            "build",
            "--locked",
            "--offline",
            "--profile",
            cargo_profile,
            *features,
        ],
        root,
        options.timeout,
    )
    if build.returncode != 0:
        fail("rebuild failed: " + build.stderr.strip()[-2000:])

    after = {"shell": sha256(shell), "library": sha256(library)}
    status = run(["git", "status", "--porcelain", "--", "Cargo.toml", "Cargo.lock"], root, 60)
    if status.returncode == 0 and status.stdout.strip():
        fail("the rebuild modified Cargo.toml or Cargo.lock")

    record = {
        "kind": "reproducible",
        "repro_version": REPRO_VERSION,
        "root": str(root),
        "profile": options.profile,
        "lock_packages": packages,
        "before": before,
        "after": after,
        "unchanged": before == after,
        "build_stdout_sha256": hashlib.sha256(build.stdout.encode()).hexdigest(),
        "build_stderr_tail": build.stderr[-1000:],
    }
    if options.json:
        pathlib.Path(options.json).write_text(
            json.dumps(record, indent=2) + "\n", encoding="utf-8"
        )
    print(
        f"repro: profile={options.profile} shell={after['shell'][:12]} "
        f"library={after['library'][:12]} unchanged={record['unchanged']}",
        file=sys.stderr,
    )
    return 0 if record["unchanged"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
