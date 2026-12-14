#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Focused tests for tools/parity/harness.py suite execution."""

from __future__ import annotations

import json
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
HARNESS = HERE.parent / "harness.py"


def check(condition: bool, message: str) -> None:
    if not condition:
        print(f"harness_selftest: FAIL: {message}", file=sys.stderr)
        raise SystemExit(1)


def run(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(HARNESS), *args],
        capture_output=True,
        text=True,
    )


def main() -> int:
    with tempfile.TemporaryDirectory(prefix="harness-selftest-") as tmp:
        root = pathlib.Path(tmp)
        suites = root / "suites.json"
        suites.write_text(
            json.dumps(
                {
                    "harness_version": "1.0",
                    "suites": {
                        "pass": {"command": ["sh", "-c", "true"]},
                        "fail": {"command": ["sh", "-c", "exit 3"]},
                        "signal": {"command": ["sh", "-c", "kill -TERM $$"]},
                        "timeout": {"command": ["sh", "-c", "sleep 5"]},
                        "missing": {
                            "command": ["sh", "-c", "true"],
                            "requires": ["HARNESS_SELFTEST_MISSING"],
                        },
                    },
                }
            )
            + "\n"
        )
        report = root / "report.jsonl"

        passed = run("--suites", str(suites), "--run", "pass", "--report", str(report))
        check(passed.returncode == 0, f"pass suite: {passed.stderr}")
        record = json.loads(report.read_text().splitlines()[-1])
        check(record["status"] == "pass" and record["exit"] == 0, "pass record")

        for name, state in (("fail", "exit"), ("signal", "signal")):
            report.unlink(missing_ok=True)
            result = run("--suites", str(suites), "--run", name, "--report", str(report))
            check(result.returncode == 1, f"{name} exits 1: {result.stderr}")
            record = json.loads(report.read_text().splitlines()[-1])
            check(record["status"] == "fail", f"{name} is not pass")
            check(record["state"] == state, f"{name} state {state}")
        check(record["signal"] == 15, "signal number recorded")

        report.unlink(missing_ok=True)
        timed = run(
            "--suites", str(suites), "--run", "timeout", "--timeout", "1",
            "--report", str(report),
        )
        check(timed.returncode == 1, "timeout exits 1")
        record = json.loads(report.read_text().splitlines()[-1])
        check(record["status"] == "fail" and record["state"] == "timeout", "timeout is fail")

        report.unlink(missing_ok=True)
        missing = run("--suites", str(suites), "--run", "missing", "--report", str(report))
        check(missing.returncode == 2, "unavailable exits 2")
        record = json.loads(report.read_text().splitlines()[-1])
        check(record["status"] == "unavailable", "unavailable is not pass")

        duplicate = run(
            "--suites", str(suites), "--run", "pass", "--run", "pass",
        )
        check(duplicate.returncode == 2, "duplicate suite request exits 2")
        check("duplicate suite requests" in duplicate.stderr, "duplicate named")

        bad = root / "bad.json"
        bad.write_text('{"harness_version":"1.0","suites":{"x":{"command":[]}}}\n')
        invalid = run("--suites", str(bad), "--run", "x")
        check(invalid.returncode == 2, "empty command rejected")

    print("harness_selftest: all checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
