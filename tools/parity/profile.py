#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Resolve and audit one build profile for the parity harness.

The gate compares a candidate shell, a candidate engine library and the pinned
native build. A release shell linked against a stale debug library, or a
library loaded from an unexpected directory, must be unusable input rather
than a report that silently mixes builds.

This module resolves the profile directory once, hashes every executable and
library, checks that the shell and library share one directory, and records
CPU, flags and data versions. `capture.sh` and `clients.sh` both call it, so
there is exactly one place where a profile is selected.

Exit status: 0 audited, 2 unusable or mismatched input.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import platform
import re
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
AUDIT_VERSION = "1.0"
PROFILE_LIBRARY = "libjsc_rs.so"
NATIVE_LIBRARY = "libJavaScriptCore.so.1"


def fail(message: str, code: int = 2) -> "NoReturn":
    print(f"profile: {message}", file=sys.stderr)
    raise SystemExit(code)


def sha256(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def identify(path: pathlib.Path, label: str) -> dict:
    resolved = path.resolve()
    record = {
        "label": label,
        "path": str(path),
        "resolved": str(resolved),
        "exists": resolved.is_file(),
        "profile_dir": str(resolved.parent),
    }
    if not record["exists"]:
        return record
    record["sha256"] = sha256(resolved)
    record["size"] = resolved.stat().st_size
    record["executable"] = os.access(resolved, os.X_OK)
    try:
        record["ldd"] = subprocess.run(
            ["ldd", str(resolved)], capture_output=True, text=True, timeout=20
        ).stdout.splitlines()
    except (OSError, subprocess.TimeoutExpired):
        record["ldd"] = []
    return record


def cpu_record() -> dict:
    record = {
        "machine": platform.machine(),
        "system": platform.system(),
        "release": platform.release(),
        "processor": platform.processor(),
    }
    cpuinfo = pathlib.Path("/proc/cpuinfo")
    if cpuinfo.is_file():
        text = cpuinfo.read_text(encoding="utf-8", errors="replace")
        model = re.search(r"^model name\s*:\s*(.+)$", text, re.MULTILINE)
        if model:
            record["model"] = model.group(1).strip()
        flags = re.search(r"^flags\s*:\s*(.+)$", text, re.MULTILINE)
        if flags:
            record["flags"] = sorted(flags.group(1).split())
    for governor in (
        pathlib.Path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
        pathlib.Path("/sys/devices/system/cpu/cpufreq/policy0/scaling_governor"),
    ):
        if governor.is_file():
            record["governor"] = governor.read_text(encoding="utf-8").strip()
            break
    try:
        record["nproc"] = os.cpu_count()
    except OSError:
        record["nproc"] = None
    try:
        record["affinity"] = sorted(os.sched_getaffinity(0))
    except AttributeError:
        record["affinity"] = None
    return record


def rustc_record() -> dict:
    record = {}
    try:
        version = subprocess.run(
            ["rustc", "--version", "--verbose"], capture_output=True, text=True, timeout=20
        )
        record["rustc"] = version.stdout.strip().splitlines()
    except (OSError, subprocess.TimeoutExpired):
        record["rustc"] = []
    try:
        cargo = subprocess.run(
            ["cargo", "--version"], capture_output=True, text=True, timeout=20
        )
        record["cargo"] = cargo.stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        record["cargo"] = None
    return record


def icu_record() -> dict:
    record = {"icuinfo": [], "params": {}, "shared": [], "tzdata": None}
    try:
        info = subprocess.run(["icuinfo"], capture_output=True, text=True, timeout=20)
        if info.returncode == 0:
            lines = info.stdout.strip().splitlines()
            record["icuinfo"] = lines
            for line in lines:
                match = re.search(r'name="([^"]+)">([^<]*)<', line)
                if match:
                    record["params"][match.group(1)] = match.group(2).strip()
    except (OSError, subprocess.TimeoutExpired):
        pass
    try:
        libraries = subprocess.run(
            ["ldconfig", "-p"], capture_output=True, text=True, timeout=20
        ).stdout.splitlines()
        record["shared"] = sorted(
            line.strip() for line in libraries if "libicu" in line
        )
    except (OSError, subprocess.TimeoutExpired):
        pass
    tzdata = pathlib.Path("/usr/share/zoneinfo/tzdata.zi")
    if tzdata.is_file():
        record["tzdata"] = {
            "path": str(tzdata),
            "sha256": sha256(tzdata),
            "size": tzdata.stat().st_size,
            "header": tzdata.read_text(encoding="utf-8", errors="replace")
            .splitlines()[:3],
        }
    return record


def git_revision(source: pathlib.Path | None) -> str | None:
    if source is None:
        return None
    try:
        result = subprocess.run(
            ["git", "-C", str(source), "rev-parse", "HEAD"],
            capture_output=True,
            text=True,
            timeout=20,
        )
        if result.returncode == 0:
            return result.stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        pass
    return None


def git_dirty(source: pathlib.Path | None) -> bool | None:
    if source is None:
        return None
    try:
        result = subprocess.run(
            ["git", "-C", str(source), "status", "--porcelain", "--untracked-files=no"],
            capture_output=True,
            text=True,
            timeout=20,
        )
        if result.returncode == 0:
            return bool(result.stdout.strip())
    except (OSError, subprocess.TimeoutExpired):
        pass
    return None


def resolve_library(directory: pathlib.Path, name: str) -> pathlib.Path | None:
    candidate = directory / name
    if candidate.is_symlink() or candidate.is_file():
        return candidate
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", help="cargo target directory")
    parser.add_argument("--profile", default="release", help="cargo profile directory")
    parser.add_argument("--shell", help="candidate jsc binary (defaults to TARGET/PROFILE/jsc)")
    parser.add_argument("--library", help="candidate engine library (defaults next to shell)")
    parser.add_argument("--native", help="pinned native jsc binary")
    parser.add_argument("--native-release", help="pinned native build directory")
    parser.add_argument("--source", help="WebKit source checkout")
    parser.add_argument("--root", help="jsc-rs checkout; records the source revision")
    parser.add_argument(
        "--require-clean",
        action="store_true",
        help="fail when tracked files under --root differ from HEAD",
    )
    parser.add_argument("--pin", default=str(HERE / "webkit-pin.json"))
    parser.add_argument("--json", help="write the audit record here")
    parser.add_argument("--print", dest="print_field", help="print one resolved field")
    options = parser.parse_args()

    if options.shell:
        shell = pathlib.Path(options.shell)
    elif options.target:
        shell = pathlib.Path(options.target) / options.profile / "jsc"
    else:
        fail("pass --shell or --target with --profile")

    if options.library:
        library = pathlib.Path(options.library)
    else:
        library = shell.parent / PROFILE_LIBRARY

    shell_record = identify(shell, "candidate_shell")
    library_record = identify(library, "candidate_library")
    if not shell_record["exists"]:
        fail(f"candidate shell is missing: {shell}")
    if not shell_record["executable"]:
        fail(f"candidate shell is not executable: {shell}")
    if not library_record["exists"]:
        fail(f"candidate library is missing: {library}")
    if shell_record["profile_dir"] != library_record["profile_dir"]:
        fail(
            "candidate shell and library come from different profiles: "
            f"{shell_record['profile_dir']} != {library_record['profile_dir']}"
        )
    profile_dir = pathlib.Path(shell_record["profile_dir"])

    native_binary = pathlib.Path(options.native) if options.native else None
    native_library = None
    if options.native_release:
        release = pathlib.Path(options.native_release)
        if native_binary is None:
            native_binary = release / "bin" / "jsc"
        native_library = resolve_library(release / "lib", NATIVE_LIBRARY)
    native_record = identify(native_binary, "native_shell") if native_binary else None
    native_library_record = (
        identify(native_library, "native_library") if native_library else None
    )
    if native_record is not None and not native_record["exists"]:
        fail(f"pinned native shell is missing: {native_binary}")
    if native_library_record is not None and not native_library_record["exists"]:
        fail(f"pinned native library is missing: {native_library}")

    pin = None
    pin_path = pathlib.Path(options.pin)
    if pin_path.is_file():
        pin = json.loads(pin_path.read_text(encoding="utf-8"))
        if native_record is not None and pin.get("native_binary_sha256"):
            if native_record["sha256"] != pin["native_binary_sha256"]:
                fail(
                    "native shell does not match webkit-pin.json: "
                    f"{native_record['sha256']} != {pin['native_binary_sha256']}"
                )
        if native_library_record is not None and pin.get("native_library_sha256"):
            if native_library_record["sha256"] != pin["native_library_sha256"]:
                fail(
                    "native library does not match webkit-pin.json: "
                    f"{native_library_record['sha256']} != {pin['native_library_sha256']}"
                )
        source = pathlib.Path(options.source) if options.source else None
        revision = git_revision(source)
        if pin.get("webkit_revision") and revision and revision != pin["webkit_revision"]:
            fail(
                f"WebKit source is at {revision}, expected {pin['webkit_revision']}"
            )

    repository = pathlib.Path(options.root) if options.root else None
    dirty = git_dirty(repository)
    if options.require_clean and dirty:
        fail(f"tracked files under {repository} differ from HEAD")
    record = {
        "kind": "profile",
        "audit_version": AUDIT_VERSION,
        "profile": options.profile,
        "profile_dir": str(profile_dir),
        "candidate_shell": shell_record,
        "candidate_library": library_record,
        "native_shell": native_record,
        "native_library": native_library_record,
        "webkit_revision": git_revision(
            pathlib.Path(options.source) if options.source else None
        ),
        "repository_revision": git_revision(repository),
        "repository_dirty": dirty,
        "pin": str(pin_path) if pin is not None else None,
        "cpu": cpu_record(),
        "toolchain": rustc_record(),
        "icu": icu_record(),
        "environment": {
            key: os.environ.get(key)
            for key in (
                "TZ",
                "LANG",
                "LC_ALL",
                "LANGUAGE",
                "CARGO_TARGET_DIR",
                "RUSTFLAGS",
                "CFLAGS",
                "CXXFLAGS",
            )
        },
        "uname": " ".join(
            [platform.system(), platform.machine(), platform.release()]
        ),
    }

    if options.json:
        pathlib.Path(options.json).write_text(
            json.dumps(record, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )

    if options.print_field:
        field = options.print_field
        if field == "profile_dir":
            print(profile_dir)
        elif field == "shell":
            print(shell_record["resolved"])
        elif field == "library":
            print(library_record["resolved"])
        elif field == "shell_sha256":
            print(shell_record["sha256"])
        elif field == "library_sha256":
            print(library_record["sha256"])
        elif field == "native":
            print(native_record["resolved"] if native_record else "")
        elif field == "native_library":
            print(native_library_record["resolved"] if native_library_record else "")
        elif field == "native_sha256":
            print(native_record["sha256"] if native_record else "")
        elif field == "native_library_sha256":
            print(native_library_record["sha256"] if native_library_record else "")
        else:
            fail(f"unknown --print field: {field}")
    else:
        print(
            f"profile: {options.profile} dir={profile_dir} "
            f"shell={shell_record['sha256'][:12]} "
            f"library={library_record['sha256'][:12]}",
            file=sys.stderr,
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
