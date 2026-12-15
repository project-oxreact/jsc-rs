#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Record tier-entry counters for every gate case.

A tier flag alone proves no tier entry. This pass runs each case in the
interpreter and again in Baseline, DFG, FTL and automatic mode with the
matching stats flag, requires identical stdout and exit status, and records
the parsed counters. Zero entries stay zero: the table reports what happened,
it does not require a tier to fire.

Exit status: 0 every case matched and every stats line parsed, 1 a behaviour
difference or missing stats line, 2 unusable input.
"""

from __future__ import annotations

import argparse
import csv
import json
import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
TIER_VERSION = "1.0"
MODES = (
    ("baseline", ("--baseline-jit", "--baseline-jit-stats"), ("entries", "compiled", "refused")),
    ("dfg", ("--dfg-tier", "--dfg-tier-stats"), ("graph_entries", "compiled", "refused", "fallback")),
    ("ftl", ("--ftl-jit", "--ftl-jit-stats"), ("entries", "compiled", "refused", "slow_exits")),
    (
        "auto",
        ("--auto-jit", "--auto-jit-stats"),
        ("baseline_entries", "ftl_entries", "baseline_compiled", "ftl_compiled", "promotions"),
    ),
)
STATS_RE = re.compile(r"^(baseline-jit|dfg-tier|ftl-jit|auto-jit):\s*(.*)$")


def fail(message: str, code: int = 2) -> "NoReturn":
    print(f"tier: {message}", file=sys.stderr)
    raise SystemExit(code)


def repository_revision(root: pathlib.Path) -> str | None:
    try:
        result = subprocess.run(
            ["git", "-C", str(root), "rev-parse", "HEAD"],
            capture_output=True,
            text=True,
            timeout=20,
        )
        if result.returncode == 0:
            return result.stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        pass
    return None


def candidate_path() -> pathlib.Path:
    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", HERE.parent.parent / "target"))
    profile = os.environ.get("PARITY_PROFILE", "release")
    return target / profile / "jsc"


def run(argv: list[str], timeout: int) -> subprocess.CompletedProcess:
    return subprocess.run(
        argv,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=timeout,
        env={
            **os.environ,
            "TZ": "UTC",
            "LANG": "C.UTF-8",
            "LC_ALL": "C.UTF-8",
            "LANGUAGE": "",
        },
    )


def parse_stats(stderr: str, tier: str) -> dict | None:
    for line in stderr.splitlines():
        match = STATS_RE.match(line.strip())
        if not match or match.group(1) != tier:
            continue
        counters = {}
        for token in match.group(2).split():
            if "=" not in token:
                continue
            key, value = token.split("=", 1)
            try:
                counters[key] = int(value)
            except ValueError:
                counters[key] = value
        counters["_line"] = line.strip()
        return counters
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cases", default=str(HERE / "cases.jsonl"))
    parser.add_argument("--candidate", default=str(candidate_path()))
    parser.add_argument("--out", default=str(HERE / "results/tier-entries.tsv"))
    parser.add_argument("--json", default=str(HERE / "results/tier-entries.json"))
    parser.add_argument("--timeout", type=int, default=60)
    parser.add_argument("--root", default=str(HERE.parent.parent))
    options = parser.parse_args()

    candidate = pathlib.Path(options.candidate)
    if not candidate.is_file():
        fail(f"candidate shell not found: {candidate}")
    cases_path = pathlib.Path(options.cases)
    if not cases_path.is_file():
        fail(f"case file not found: {cases_path}")
    cases = [
        json.loads(line)
        for line in cases_path.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    if not cases:
        fail("zero cases")

    rows = []
    records = []
    red = False
    for case in cases:
        reference = run([str(candidate), "--no-jit", *case["args"]], options.timeout)
        for mode, flags, fields in MODES:
            process = run([str(candidate), *flags, *case["args"]], options.timeout)
            stats = parse_stats(process.stderr.decode("utf-8", "replace"), flags[0].removeprefix("--"))
            same = (
                process.returncode == reference.returncode
                and process.stdout == reference.stdout
            )
            if not same:
                red = True
            if stats is None:
                red = True
            row = {
                "case": case["name"],
                "mode": mode,
                "exit": process.returncode,
                "stdout_matches": same,
                "stats_parsed": stats is not None,
            }
            for field in fields:
                row[field] = None if stats is None else stats.get(field)
            rows.append(row)
            records.append({**row, "stats": stats})
            print(
                f"tier: {case['name']} {mode} exit={row['exit']} "
                f"stdout_matches={same} stats={stats is not None} "
                + " ".join(f"{field}={row[field]}" for field in fields),
                file=sys.stderr,
            )

    out = pathlib.Path(options.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    counter_fields = []
    for _, _, fields in MODES:
        for field in fields:
            if field not in counter_fields:
                counter_fields.append(field)
    with open(out, "w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(
            handle,
            fieldnames=["case", "mode", "exit", "stdout_matches", "stats_parsed"]
            + counter_fields,
            delimiter="\t",
            lineterminator="\n",
            extrasaction="ignore",
            restval="-",
        )
        writer.writeheader()
        writer.writerows(rows)
    pathlib.Path(options.json).write_text(
        json.dumps(
            {
                "kind": "tier-entries",
                "tier_version": TIER_VERSION,
                "candidate": str(candidate),
                "repository_revision": repository_revision(
                    pathlib.Path(options.root)
                ),
                "records": records,
                "ok": not red,
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    print(
        f"tier: rows={len(rows)} red={int(red)} out={out}",
        file=sys.stderr,
    )
    return 1 if red else 0


if __name__ == "__main__":
    raise SystemExit(main())
