#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Versioned, reusable parity harness for owners 01-10.

Two jobs:

* Partition the ignored integration tests by their recorded prerequisite, so
  a missing native build is an explicit, owned prerequisite rather than a
  silently skipped case.
* Run named suites from `suites.json` with a wall-clock bound, record exit,
  stream hashes and durations in JSONL, and classify every suite as pass,
  fail or unavailable-with-reason. A suite is never silently skipped.

Exit status: 0 every requested suite passed, 1 any suite failed, 2 unusable
input or an unavailable suite was requested explicitly.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
HARNESS_VERSION = "1.0"
DEFAULT_SUITES = HERE / "suites.json"
IGNORE_RE = re.compile(r'#\[ignore(?:\s*=\s*"((?:[^"\\]|\\.)*)")?\]')
PREREQUISITES = {
    "NATIVE_JSC": "bounded native reference shell",
    "WEBKIT_RELEASE": "native JSCOnly build directory",
    "WEBKIT_SOURCE": "pinned WebKit checkout",
    "RUST_SHELL": "candidate shell wrapper",
    "OXREACT_SOURCE": "OxReact application checkout",
    "Node": "Node.js for the OxReact fixtures",
    "KIT": "finish-map kit with Test262 inputs",
    "timeout": "per-case wall-clock bound",
    "timing": "release timing run",
    "release": "release profile build",
    "measurement": "untimed measurement run",
}


def fail(message: str, code: int = 2) -> "NoReturn":
    print(f"harness: {message}", file=sys.stderr)
    raise SystemExit(code)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def classify_reason(reason: str | None) -> list[str]:
    if not reason:
        return ["unstated"]
    found = []
    for key in PREREQUISITES:
        if re.search(rf"\b{re.escape(key)}\b", reason):
            found.append(key)
    return found or ["other"]


def partition(tests: pathlib.Path) -> dict:
    if not tests.is_dir():
        fail(f"tests directory not found: {tests}")
    exact: dict[str, int] = {}
    buckets: dict[str, list[str]] = {key: [] for key in PREREQUISITES}
    buckets["unstated"] = []
    buckets["other"] = []
    files = 0
    total = 0
    for path in sorted(tests.rglob("*.rs")):
        text = path.read_text(encoding="utf-8", errors="replace")
        matches = IGNORE_RE.findall(text)
        if not matches:
            continue
        files += 1
        for raw in matches:
            reason = raw.replace('\\"', '"') if raw else ""
            exact[reason] = exact.get(reason, 0) + 1
            total += 1
            for bucket in classify_reason(reason):
                buckets.setdefault(bucket, []).append(str(path.relative_to(tests)))
    return {
        "kind": "ignored-partitions",
        "harness_version": HARNESS_VERSION,
        "tests_dir": str(tests),
        "files": files,
        "ignored": total,
        "exact": dict(sorted(exact.items(), key=lambda item: (-item[1], item[0]))),
        "buckets": {
            key: {"count": len(value), "files": sorted(set(value))}
            for key, value in buckets.items()
        },
        "prerequisites": PREREQUISITES,
    }


def counts_only(record: dict) -> str:
    return "\n".join(
        f"{count:7d} {reason or 'no reason supplied'}"
        for reason, count in record["exact"].items()
    )


DEFAULT_ENV = {
    "PARITY_PROFILE": "release",
    "PARITY_SPEED_MODE": "auto",
}


def expand(value: str) -> str:
    text = value
    for key, default in DEFAULT_ENV.items():
        if not os.environ.get(key):
            text = text.replace(f"${{{key}}}", default).replace(f"${key}", default)
    return os.path.expandvars(os.path.expanduser(text))


def missing_prerequisites(suite: dict) -> list[str]:
    missing = []
    for name in suite.get("requires", []):
        if name.startswith("path:"):
            path = pathlib.Path(expand(name[len("path:"):]))
            if not path.exists():
                missing.append(f"path {path}")
        elif name.startswith("feature:"):
            # Feature availability is decided by the build; the suite itself
            # reports a hard failure when a flag is rejected.
            continue
        elif not os.environ.get(name):
            missing.append(f"env {name}")
    return missing


def load_suites(path: pathlib.Path) -> dict:
    if not path.is_file():
        fail(f"suite file not found: {path}")
    data = json.loads(path.read_text(encoding="utf-8"))
    if data.get("harness_version") != HARNESS_VERSION:
        fail(
            f"suite file version {data.get('harness_version')!r} does not match "
            f"harness {HARNESS_VERSION}"
        )
    suites = data.get("suites")
    if not isinstance(suites, dict) or not suites:
        fail("suite file needs a non-empty suites object")
    for name, suite in suites.items():
        if not isinstance(name, str) or not name:
            fail("suite names must be non-empty strings")
        command = suite.get("command")
        if (
            not isinstance(command, list)
            or not command
            or not all(isinstance(part, str) and part for part in command)
        ):
            fail(f"suite {name!r} needs a non-empty string command")
    return data


def run_suite(name: str, suite: dict, timeout: int) -> dict:
    missing = missing_prerequisites(suite)
    if missing:
        return {
            "kind": "suite",
            "suite": name,
            "status": "unavailable",
            "missing": missing,
            "description": suite.get("description"),
        }
    command = [expand(part) for part in suite["command"]]
    started = time.monotonic()
    try:
        process = subprocess.run(
            command,
            cwd=suite.get("cwd") or str(HERE.parent.parent),
            capture_output=True,
            timeout=timeout,
            env={**os.environ, **suite.get("env", {})},
        )
        status = "pass" if process.returncode == 0 else "fail"
        stdout, stderr, code = process.stdout, process.stderr, process.returncode
        state = "exit" if code >= 0 else "signal"
    except subprocess.TimeoutExpired as expired:
        status = "fail"
        stdout = expired.stdout or b""
        stderr = expired.stderr or b""
        code = "timeout"
        state = "timeout"
    except FileNotFoundError as error:
        return {
            "kind": "suite",
            "suite": name,
            "status": "unavailable",
            "missing": [str(error)],
            "description": suite.get("description"),
        }
    elapsed = round(time.monotonic() - started, 3)
    return {
        "kind": "suite",
        "suite": name,
        "status": status,
        "state": state,
        "exit": code,
        "signal": (-code) if isinstance(code, int) and code < 0 else None,
        "seconds": elapsed,
        "command": command,
        "description": suite.get("description"),
        "stdout_sha256": sha256_bytes(stdout),
        "stderr_sha256": sha256_bytes(stderr),
        "stdout_tail": stdout.decode("utf-8", "backslashreplace")[-2000:],
        "stderr_tail": stderr.decode("utf-8", "backslashreplace")[-2000:],
    }


def markdown(records: list[dict]) -> str:
    lines = [
        "# Parity harness report",
        "",
        f"Harness version: `{HARNESS_VERSION}`",
        "",
        "| suite | status | exit | seconds | note |",
        "| --- | --- | --- | ---: | --- |",
    ]
    for record in records:
        note = record.get("description") or ""
        if record["status"] == "unavailable":
            note = "missing " + ", ".join(record.get("missing", []))
        lines.append(
            f"| {record['suite']} | {record['status']} | "
            f"{record.get('exit', '')} | {record.get('seconds', '')} | {note} |"
        )
    lines.append("")
    lines.append(
        "Every suite is classified pass, fail or unavailable with a named "
        "prerequisite. No suite is silently skipped."
    )
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--partition", metavar="TESTS_DIR", help="scan ignored tests")
    parser.add_argument("--counts-only", action="store_true")
    parser.add_argument("--json", help="write partition or run records here")
    parser.add_argument("--suites", default=str(DEFAULT_SUITES))
    parser.add_argument("--list", action="store_true", help="list suites")
    parser.add_argument("--run", action="append", default=[], help="run one suite")
    parser.add_argument("--all", action="store_true", help="run every suite")
    parser.add_argument("--timeout", type=int, default=900)
    parser.add_argument("--report", help="append suite JSONL records here")
    parser.add_argument("--markdown", help="write a Markdown summary here")
    options = parser.parse_args()

    if options.partition:
        record = partition(pathlib.Path(options.partition))
        if options.counts_only:
            print(counts_only(record))
        else:
            text = json.dumps(record, indent=2) + "\n"
            if options.json:
                pathlib.Path(options.json).write_text(text, encoding="utf-8")
            else:
                print(text, end="")
        return 0

    suites = load_suites(pathlib.Path(options.suites))
    if options.list:
        for name, suite in suites["suites"].items():
            missing = missing_prerequisites(suite)
            state = "unavailable: " + ", ".join(missing) if missing else "ready"
            print(f"{name}\t{state}\t{suite.get('description', '')}")
        return 0

    selected = list(suites["suites"]) if options.all else options.run
    if not selected:
        fail("pass --list, --all, --run NAME or --partition TESTS_DIR")
    unknown = [name for name in selected if name not in suites["suites"]]
    if unknown:
        fail("unknown suites: " + ", ".join(unknown))
    duplicates = sorted({name for name in selected if selected.count(name) > 1})
    if duplicates:
        fail("duplicate suite requests: " + ", ".join(duplicates))

    records = []
    for name in selected:
        record = run_suite(name, suites["suites"][name], options.timeout)
        records.append(record)
        print(
            f"harness: {name} {record['status']}"
            + (
                " missing " + ", ".join(record.get("missing", []))
                if record["status"] == "unavailable"
                else f" exit={record.get('exit')} seconds={record.get('seconds')}"
            ),
            file=sys.stderr,
        )
        if record["status"] == "fail":
            tail = (record.get("stderr_tail") or record.get("stdout_tail") or "").strip()
            if tail:
                print(tail, file=sys.stderr)

    if options.report:
        with open(options.report, "a", encoding="utf-8") as handle:
            for record in records:
                handle.write(json.dumps(record, ensure_ascii=False) + "\n")
    if options.markdown:
        pathlib.Path(options.markdown).write_text(markdown(records), encoding="utf-8")

    if any(record["status"] == "fail" for record in records):
        return 1
    if any(record["status"] == "unavailable" for record in records) and not options.all:
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
