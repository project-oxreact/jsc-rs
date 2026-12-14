#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Publish a seeded slowdown negative control for the paired speed gate.

Writes a synthetic perf directory with the eleven kernels and deterministic
samples, then runs `speed_gate.py --raw`. The arithmetic kernel is multiplied
by a fixed factor. The script succeeds only when the gate exits nonzero and
records the kernel as slow, and it leaves the raw ratios, lower and upper
bounds and the gate exit in the output directory.

This is a harness control, not an engine timing claim.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import random
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
CASES = (
    "launch",
    "arithmetic",
    "calls",
    "field",
    "array",
    "typed",
    "allocate",
    "json",
    "regexp",
    "promise",
    "wasm",
)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True)
    parser.add_argument("--case", default="arithmetic")
    parser.add_argument("--factor", type=float, default=2.0)
    parser.add_argument("--repetitions", type=int, default=7)
    parser.add_argument("--seed", type=int, default=4637)
    options = parser.parse_args()

    if options.case not in CASES:
        print(f"seed: unknown case {options.case}", file=sys.stderr)
        return 2
    out = pathlib.Path(options.out)
    out.mkdir(parents=True, exist_ok=True)
    manifest = {
        "cases": {case: f"print(42) /* {case} */" for case in CASES},
        "repetitions": options.repetitions,
        "executables": [
            {"sha256": "a" * 64, "role": "reference"},
            {"sha256": "b" * 64, "role": "candidate"},
        ],
        "control": {
            "kind": "seeded-slowdown",
            "case": options.case,
            "factor": options.factor,
            "seed": options.seed,
        },
    }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")

    rng = random.Random(options.seed)
    rows = []
    for case in CASES:
        for index in range(-1, options.repetitions):
            reference = 10.0 + rng.uniform(-1.0, 1.0)
            candidate = reference + rng.uniform(-0.2, 0.2)
            if case == options.case:
                candidate *= options.factor
            rows.append(
                {
                    "case": case,
                    "index": index,
                    "runs": {
                        "cpp": {
                            "rc": 0,
                            "err": "",
                            "out": "42\n",
                            "ms": reference,
                        },
                        "auto": {
                            "rc": 0,
                            "err": "",
                            "out": "42\n",
                            "ms": candidate,
                        },
                    },
                }
            )
    with open(out / "runs.jsonl", "w", encoding="utf-8") as handle:
        for row in rows:
            handle.write(json.dumps(row) + "\n")

    summary = out / "speed-summary.json"
    tsv = out / "speed.tsv"
    gate = subprocess.run(
        [
            sys.executable,
            str(HERE / "speed_gate.py"),
            str(out),
            "--mode",
            "auto",
            "--raw",
            "--json",
            str(summary),
        ],
        capture_output=True,
        text=True,
    )
    tsv.write_text(gate.stdout, encoding="utf-8")
    record = json.loads(summary.read_text()) if summary.is_file() else {}
    record["gate_exit"] = gate.returncode
    record["control"] = {
        "case": options.case,
        "factor": options.factor,
        "seed": options.seed,
        "repetitions": options.repetitions,
    }
    if summary.is_file():
        summary.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    slow = [
        row
        for row in record.get("records", [])
        if row.get("case") == options.case and row.get("status") == "slow"
    ]
    print(gate.stderr, end="", file=sys.stderr)
    print(
        f"seed: gate_exit={gate.returncode} slow={bool(slow)} "
        f"raw={tsv} summary={summary}",
        file=sys.stderr,
    )
    if gate.returncode != 1 or not slow:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
