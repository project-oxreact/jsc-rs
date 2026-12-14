#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Paired per-kernel speed gate with bootstrap bounds.

Reads a measured run directory containing `manifest.json` and `runs.jsonl`
(one row per case and round, holding the reference and candidate samples) and
prints one TSV row per kernel with the paired median, the 95% percentile
bootstrap interval and a status. A kernel is `slow` when the lower bound is
above the threshold; `inconclusive` when only the upper bound is above; and
`within` otherwise.

The gate is diagnostic: it cannot certify a whole engine. It refuses a wrong
case set, one executable used twice, duplicate rounds, missing rounds, empty
output, mismatched stdout or non-positive timings.

Exit status: 0 every kernel within, 1 at least one kernel slow or
inconclusive, 2 unusable input.
"""

from __future__ import annotations

import argparse
import csv
import json
import pathlib
import random
import statistics
import sys

EXPECTED_CASES = set(
    "launch arithmetic calls field array typed allocate json regexp promise wasm".split()
)
SPEED_VERSION = "1.0"
DEFAULT_SEED = 4637


def fail(message: str) -> "NoReturn":
    print(f"speed: {message}", file=sys.stderr)
    raise SystemExit(2)


def load_manifest(path: pathlib.Path) -> dict:
    manifest_path = path / "manifest.json"
    if not manifest_path.is_file():
        fail(f"manifest not found: {manifest_path}")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    cases = manifest.get("cases")
    if not isinstance(cases, dict) or set(cases) != EXPECTED_CASES:
        fail("manifest case set does not match the eleven kernels")
    executables = manifest.get("executables")
    if not isinstance(executables, list) or len(executables) != 2:
        fail("manifest needs exactly two executables")
    hashes = {entry.get("sha256") for entry in executables}
    if len(hashes) != 2 or None in hashes:
        fail("the two executables must have distinct recorded sha256 hashes")
    repetitions = manifest.get("repetitions")
    if not isinstance(repetitions, int) or repetitions < 5:
        fail("manifest repetitions must be at least 5")
    return manifest


def load_runs(path: pathlib.Path, mode: str) -> dict:
    runs_path = path / "runs.jsonl"
    if not runs_path.is_file():
        fail(f"runs file not found: {runs_path}")
    by_case: dict[str, dict[int, dict]] = {case: {} for case in EXPECTED_CASES}
    for number, line in enumerate(runs_path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        row = json.loads(line)
        case = row.get("case")
        index = row.get("index")
        if case not in by_case:
            fail(f"{runs_path}:{number}: unknown case {case!r}")
        if not isinstance(index, int):
            fail(f"{runs_path}:{number}: index must be an integer")
        if index in by_case[case]:
            fail(f"{runs_path}:{number}: duplicate {case} index {index}")
        samples = row.get("runs")
        if not isinstance(samples, dict) or "cpp" not in samples or mode not in samples:
            fail(f"{runs_path}:{number}: runs needs cpp and {mode}")
        reference = samples["cpp"]
        candidate = samples[mode]
        for label, sample in (("cpp", reference), (mode, candidate)):
            if not isinstance(sample, dict):
                fail(f"{runs_path}:{number}: {case} {label} sample is not an object")
            if sample.get("rc") != 0:
                fail(f"{runs_path}:{number}: {case} {label} exited {sample.get('rc')}")
            if sample.get("err"):
                fail(f"{runs_path}:{number}: {case} {label} wrote stderr")
            if not sample.get("out"):
                fail(f"{runs_path}:{number}: {case} {label} wrote no stdout")
            if not isinstance(sample.get("ms"), (int, float)) or sample["ms"] <= 0:
                fail(f"{runs_path}:{number}: {case} {label} has no positive time")
        if reference["out"] != candidate["out"]:
            fail(f"{runs_path}:{number}: {case} stdout differs between builds")
        by_case[case][index] = {
            "ratio": candidate["ms"] / reference["ms"],
            "cpp_ms": reference["ms"],
            "candidate_ms": candidate["ms"],
        }
    return by_case


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", help="perf directory with manifest.json and runs.jsonl")
    parser.add_argument(
        "--mode",
        default="auto",
        choices=("auto", "rust", "interpreter", "baseline", "dfg", "ftl"),
    )
    parser.add_argument("--threshold", type=float, default=1.05)
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    parser.add_argument("--resamples", type=int, default=10000)
    parser.add_argument("--raw", action="store_true", help="include raw paired ratios")
    parser.add_argument("--json", help="write per-kernel records here")
    options = parser.parse_args()

    path = pathlib.Path(options.directory)
    manifest = load_manifest(path)
    repetitions = manifest["repetitions"]
    by_case = load_runs(path, options.mode)
    expected_indices = set(range(-1, repetitions))

    rng = random.Random(options.seed)
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    header = ["mode", "case", "pairs", "paired_median", "low95", "high95", "status"]
    if options.raw:
        header.append("raw_ratios")
    writer.writerow(header)

    records = []
    red = False
    for case in sorted(by_case):
        samples = by_case[case]
        if set(samples) != expected_indices:
            fail(
                f"{case}: expected rounds {sorted(expected_indices)}, "
                f"got {sorted(samples)}"
            )
        values = [samples[index]["ratio"] for index in range(repetitions)]
        median = statistics.median(values)
        boot = sorted(
            statistics.median(rng.choices(values, k=len(values)))
            for _ in range(options.resamples)
        )
        low = boot[int(0.025 * options.resamples)]
        high = boot[int(0.975 * options.resamples)]
        if low > options.threshold:
            status = "slow"
        elif high > options.threshold:
            status = "inconclusive"
        else:
            status = "within"
        red |= status != "within"
        row = [options.mode, case, repetitions, round(median, 4), round(low, 4), round(high, 4), status]
        if options.raw:
            row.append(",".join(f"{value:.4f}" for value in values))
        writer.writerow(row)
        records.append(
            {
                "mode": options.mode,
                "case": case,
                "pairs": repetitions,
                "paired_median": median,
                "low95": low,
                "high95": high,
                "status": status,
                "raw_ratios": values,
                "cpp_ms": [samples[index]["cpp_ms"] for index in range(repetitions)],
                "candidate_ms": [
                    samples[index]["candidate_ms"] for index in range(repetitions)
                ],
            }
        )

    if options.json:
        pathlib.Path(options.json).write_text(
            json.dumps(
                {
                    "kind": "speed-gate",
                    "speed_version": SPEED_VERSION,
                    "mode": options.mode,
                    "threshold": options.threshold,
                    "seed": options.seed,
                    "records": records,
                    "ok": not red,
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
    if red:
        for record in records:
            if record["status"] != "within":
                print(
                    f"speed: {record['status'].upper()} {record['case']} "
                    f"low95={record['low95']:.4f} high95={record['high95']:.4f}",
                    file=sys.stderr,
                )
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
