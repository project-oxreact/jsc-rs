#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Repeatable opt-in GC stress and telemetry driver for the Rust JSC shell.

Exercises churn, retained-root stability, and untruncated 1,000+ collection
workloads against ``jsc --gc-stats`` while verifying that telemetry remains off
by default when ``--gc-stats`` is omitted. Reports raw event counts, pause
percentiles (combined, Eden, and Full), live/peak byte stability, and exact
sample coverage.

Exit status:
  0: all requested scenarios and telemetry invariants passed
  1: a scenario run, off-by-default check, native parity check, or telemetry
     invariant failed
  2: malformed or missing CLI/input configuration
"""

from __future__ import annotations

import argparse
import csv
import json
import os
import pathlib
import subprocess
import sys
from typing import Any

HERE = pathlib.Path(__file__).resolve().parent
GC_STATS_PREFIX = "gc-stats: "

REQUIRED_FIELDS = (
    "collections",
    "eden",
    "full",
    "pause_samples",
    "eden_pause_samples",
    "full_pause_samples",
    "live_cells",
    "young_cells",
    "old_cells",
    "roots",
    "live_bytes",
    "peak_live_cells",
    "peak_live_bytes",
    "allocated_cells",
    "allocated_bytes",
    "freed_cells",
    "freed_bytes",
    "promoted_cells",
    "weaks_cleared",
    "weak_refs_cleared",
    "ephemeron_marks",
    "stale_edges",
    "pause_total_ns",
    "pause_min_ns",
    "pause_mean_ns",
    "pause_p50_ns",
    "pause_p95_ns",
    "pause_p99_ns",
    "pause_max_ns",
    "eden_pause_total_ns",
    "eden_pause_p50_ns",
    "eden_pause_p95_ns",
    "eden_pause_p99_ns",
    "eden_pause_max_ns",
    "full_pause_total_ns",
    "full_pause_p50_ns",
    "full_pause_p95_ns",
    "full_pause_p99_ns",
    "full_pause_max_ns",
)

DEFAULT_SCENARIOS = (
    "repeated_json_churn",
    "unique_json_churn",
    "retained_roots_stability",
    "collections_1000",
)


class TelemetryError(ValueError):
    """Raised when gc-stats output is missing, malformed, or violates invariants."""


def parse_gc_stats(stderr: str) -> dict[str, int]:
    """Parse and strictly validate a single ``gc-stats:`` line from stderr."""
    matches = [
        line for line in stderr.splitlines() if line.startswith(GC_STATS_PREFIX)
    ]
    if not matches:
        raise TelemetryError("missing 'gc-stats:' line in stderr")
    if len(matches) > 1:
        raise TelemetryError(
            f"expected a single 'gc-stats:' line, found {len(matches)}"
        )
    payload = matches[0][len(GC_STATS_PREFIX) :].strip()
    if not payload:
        raise TelemetryError("empty 'gc-stats:' payload")

    parsed: dict[str, int] = {}
    for token in payload.split():
        if "=" not in token:
            raise TelemetryError(f"malformed gc-stats token {token!r}: expected key=value")
        key, raw = token.split("=", 1)
        if not key:
            raise TelemetryError(f"empty key in gc-stats token {token!r}")
        if key in parsed:
            raise TelemetryError(f"duplicate gc-stats field {key!r}")
        if not raw or not raw.isdigit():
            raise TelemetryError(
                f"invalid non-negative integer for gc-stats field {key!r}: {raw!r}"
            )
        parsed[key] = int(raw)

    missing = [field for field in REQUIRED_FIELDS if field not in parsed]
    if missing:
        raise TelemetryError(
            "missing required gc-stats fields: " + ", ".join(missing)
        )
    return parsed


def validate_gc_stats(stats: dict[str, int]) -> dict[str, Any]:
    """Validate structural invariants and compute raw-event sample coverage."""
    collections = stats["collections"]
    eden = stats["eden"]
    full = stats["full"]
    if collections != eden + full:
        raise TelemetryError(
            f"collections ({collections}) != eden ({eden}) + full ({full})"
        )

    pause_samples = stats["pause_samples"]
    eden_samples = stats["eden_pause_samples"]
    full_samples = stats["full_pause_samples"]
    if pause_samples > collections:
        raise TelemetryError(
            f"pause_samples ({pause_samples}) exceeds collections ({collections})"
        )
    if eden_samples > eden:
        raise TelemetryError(
            f"eden_pause_samples ({eden_samples}) exceeds eden ({eden})"
        )
    if full_samples > full:
        raise TelemetryError(
            f"full_pause_samples ({full_samples}) exceeds full ({full})"
        )
    if pause_samples != eden_samples + full_samples:
        raise TelemetryError(
            f"pause_samples ({pause_samples}) != eden_pause_samples ({eden_samples}) + full_pause_samples ({full_samples})"
        )

    if stats["live_cells"] != stats["young_cells"] + stats["old_cells"]:
        raise TelemetryError(
            f"live_cells ({stats['live_cells']}) != young_cells ({stats['young_cells']}) + old_cells ({stats['old_cells']})"
        )
    if stats["peak_live_cells"] < stats["live_cells"]:
        raise TelemetryError(
            f"peak_live_cells ({stats['peak_live_cells']}) < live_cells ({stats['live_cells']})"
        )
    if stats["peak_live_bytes"] < stats["live_bytes"]:
        raise TelemetryError(
            f"peak_live_bytes ({stats['peak_live_bytes']}) < live_bytes ({stats['live_bytes']})"
        )
    if stats["allocated_cells"] < stats["freed_cells"]:
        raise TelemetryError(
            f"allocated_cells ({stats['allocated_cells']}) < freed_cells ({stats['freed_cells']})"
        )
    if stats["allocated_bytes"] < stats["freed_bytes"]:
        raise TelemetryError(
            f"allocated_bytes ({stats['allocated_bytes']}) < freed_bytes ({stats['freed_bytes']})"
        )
    if stats["stale_edges"] != 0:
        raise TelemetryError(
            f"non-zero stale_edges reported: {stats['stale_edges']}"
        )

    p_tot = stats["pause_total_ns"]
    p_min = stats["pause_min_ns"]
    p_mean = stats["pause_mean_ns"]
    p_p50 = stats["pause_p50_ns"]
    p_p95 = stats["pause_p95_ns"]
    p_p99 = stats["pause_p99_ns"]
    p_max = stats["pause_max_ns"]
    e_tot = stats["eden_pause_total_ns"]
    e_p50 = stats["eden_pause_p50_ns"]
    e_p95 = stats["eden_pause_p95_ns"]
    e_p99 = stats["eden_pause_p99_ns"]
    e_max = stats["eden_pause_max_ns"]
    f_tot = stats["full_pause_total_ns"]
    f_p50 = stats["full_pause_p50_ns"]
    f_p95 = stats["full_pause_p95_ns"]
    f_p99 = stats["full_pause_p99_ns"]
    f_max = stats["full_pause_max_ns"]

    if e_tot + f_tot != p_tot:
        raise TelemetryError(
            f"eden_pause_total_ns ({e_tot}) + full_pause_total_ns ({f_tot}) != pause_total_ns ({p_tot})"
        )
    if not (p_min <= p_mean <= p_max <= p_tot):
        raise TelemetryError(
            f"invalid combined pause ordering: min={p_min} mean={p_mean} max={p_max} total={p_tot}"
        )
    if not (p_p50 <= p_p95 <= p_p99 <= p_max):
        raise TelemetryError(
            f"non-monotonic combined percentiles: p50={p_p50} p95={p_p95} p99={p_p99} max={p_max}"
        )
    if not (e_p50 <= e_p95 <= e_p99 <= e_max <= e_tot):
        raise TelemetryError(
            f"non-monotonic eden percentiles: p50={e_p50} p95={e_p95} p99={e_p99} max={e_max} total={e_tot}"
        )
    if not (f_p50 <= f_p95 <= f_p99 <= f_max <= f_tot):
        raise TelemetryError(
            f"non-monotonic full percentiles: p50={f_p50} p95={f_p95} p99={f_p99} max={f_max} total={f_tot}"
        )
    if pause_samples == 0 and (p_tot != 0 or p_max != 0):
        raise TelemetryError(
            f"pause_samples == 0 but pause_total_ns={p_tot} pause_max_ns={p_max}"
        )

    untruncated = (
        pause_samples == collections
        and eden_samples == eden
        and full_samples == full
    )
    coverage_ratio = 1.0 if collections == 0 else pause_samples / collections
    return {
        "collections": collections,
        "pause_samples": pause_samples,
        "eden": eden,
        "eden_pause_samples": eden_samples,
        "full": full,
        "full_pause_samples": full_samples,
        "untruncated": untruncated,
        "coverage_ratio": coverage_ratio,
    }


def build_scenario_script(
    name: str, waves: int, target_collections: int
) -> tuple[str, dict[str, Any]]:
    """Return deterministic JS source and expectations for a built-in scenario."""
    if name == "repeated_json_churn":
        script = f"""
const retained = [];
for (let i = 0; i < 24; i++) {{
    retained.push(JSON.parse('{{"slot":' + i + ',"kind":"rep"}}'));
}}
function wave(w) {{
    let acc = 0;
    for (let i = 0; i < 100; i++) {{
        let obj = JSON.parse('{{"id":' + i + ',"name":"item","tags":["a","b","c"]}}');
        acc += obj.id + obj.tags.length;
    }}
    edenGC();
    return acc;
}}
let checksum = 0;
let first = 0, last = 0;
for (let w = 0; w < {waves}; w++) {{
    checksum += wave(w);
    fullGC();
    let sz = gcHeapSize();
    if (w === 0) first = sz;
    last = sz;
}}
print("SEMANTIC scenario=repeated_json_churn waves={waves} retained=" + retained.length + " checksum=" + checksum);
print("HEAP first=" + first + " last=" + last + " stable=" + (first > 0 && first === last));
"""
        return script.strip() + "\n", {
            "min_collections": waves * 2,
            "min_eden": waves,
            "min_full": waves,
            "expect_heap_stable": True,
        }

    if name == "unique_json_churn":
        script = f"""
const retained = [];
for (let i = 0; i < 24; i++) {{
    retained.push(JSON.parse('{{"slot":' + i + ',"kind":"uniq"}}'));
}}
function wave(w) {{
    let acc = 0;
    for (let i = 0; i < 80; i++) {{
        let k = 'u_' + ((w * 13 + i) % 64);
        let obj = JSON.parse('{{"' + k + '":' + i + ',"v":"p_' + i + '"}}');
        acc += obj[k];
    }}
    edenGC();
    return acc;
}}
let checksum = 0;
let first = 0, last = 0;
for (let w = 0; w < {waves}; w++) {{
    checksum += wave(w);
    fullGC();
    let sz = gcHeapSize();
    if (w === 0) first = sz;
    last = sz;
}}
print("SEMANTIC scenario=unique_json_churn waves={waves} retained=" + retained.length + " checksum=" + checksum);
print("HEAP first=" + first + " last=" + last + " stable=" + (first > 0 && first === last));
"""
        return script.strip() + "\n", {
            "min_collections": waves * 2,
            "min_eden": waves,
            "min_full": waves,
            "expect_heap_stable": True,
        }

    if name == "retained_roots_stability":
        script = f"""
const retained = [];
const wm = new WeakMap();
for (let i = 0; i < 32; i++) {{
    let key = JSON.parse('{{"slot":' + i + ',"tag":"root_' + i + '"}}');
    wm.set(key, {{ weight: i + 1 }});
    retained.push(key);
}}
function wave(w) {{
    let acc = 0;
    let grow = [];
    let tmp = [];
    for (let i = 0; i < 80; i++) {{
        let o = JSON.parse('{{"x":' + i + ',"arr":[1,2,3,4]}}');
        grow.push(i, i + 1, i + 2, i + 3);
        tmp.push(o);
        acc += o.x + o.arr.length;
    }}
    let wr = new WeakRef(tmp[40]);
    wm.set(tmp[10], {{ dead: true }});
    edenGC();
    return [acc + grow.length, wr];
}}
let checksum = 0;
let warmupWave = {waves} > 1 ? 1 : 0;
let first = 0, last = 0;
for (let w = 0; w < {waves}; w++) {{
    let res = wave(w);
    checksum += res[0];
    let deadWr = res[1];
    res = null;
    releaseWeakRefs();
    fullGC();
    if (deadWr.deref() !== undefined) throw new Error("WeakRef survived wave " + w);
    let sz = gcHeapSize();
    if (w === warmupWave) first = sz;
    last = sz;
}}
let retainedWeight = 0;
for (let i = 0; i < retained.length; i++) {{
    retainedWeight += wm.get(retained[i]).weight;
}}
print("SEMANTIC scenario=retained_roots_stability waves={waves} retained=" + retained.length + " weight=" + retainedWeight + " checksum=" + checksum);
print("HEAP first=" + first + " last=" + last + " stable=" + (first > 0 && Math.abs(last - first) <= 256));
"""
        return script.strip() + "\n", {
            "min_collections": waves * 2,
            "min_eden": waves,
            "min_full": waves,
            "min_ephemeron_marks": 1,
            "min_weak_refs_cleared": waves,
            "expect_heap_stable": True,
        }

    if name == "collections_1000":
        full_every = 10
        expected_full = target_collections // full_every
        expected_eden = target_collections - expected_full
        script = f"""
const retained = [];
for (let i = 0; i < 16; i++) {{
    retained.push({{ id: i, label: "r" + i }});
}}
function cycle(i) {{
    let a = {{ v: i, pair: [i, i + 1] }};
    let b = {{ w: a.v + a.pair[1] }};
    if ((i + 1) % {full_every} === 0) {{
        fullGC();
    }} else {{
        edenGC();
    }}
    return b.w;
}}
let checksum = 0;
for (let i = 0; i < {target_collections}; i++) {{
    checksum += cycle(i);
}}
print("SEMANTIC scenario=collections_1000 target={target_collections} retained=" + retained.length + " checksum=" + checksum);
"""
        return script.strip() + "\n", {
            "min_collections": target_collections,
            "min_eden": expected_eden,
            "min_full": expected_full,
            "expect_heap_stable": False,
        }

    raise ValueError(f"unknown scenario {name!r}")


def semantic_lines(stdout: str) -> list[str]:
    return [line for line in stdout.splitlines() if line.startswith("SEMANTIC ")]


def run_shell(
    shell: str,
    script: str,
    *,
    gc_stats: bool,
    max_instructions: int,
    timeout: int,
    is_file: bool = False,
) -> subprocess.CompletedProcess[str]:
    cmd = [shell, "--max-instructions", str(max_instructions)]
    if gc_stats:
        cmd.append("--gc-stats")
    if is_file:
        cmd.append(script)
    else:
        cmd.extend(["-e", script])
    env = {**os.environ, "TZ": "UTC"}
    return subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        timeout=timeout,
        env=env,
        check=False,
    )


def run_native_shell(
    native: str, script: str, *, timeout: int, is_file: bool = False
) -> subprocess.CompletedProcess[str]:
    cmd = [native, script] if is_file else [native, "-e", script]
    env = {**os.environ, "TZ": "UTC"}
    return subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        timeout=timeout,
        env=env,
        check=False,
    )


def run_scenario(
    *,
    name: str,
    script: str,
    expectations: dict[str, Any],
    rust: str,
    native: str | None,
    repeats: int,
    max_instructions: int,
    timeout: int,
    verify_off_by_default: bool,
    require_untruncated: bool,
    is_file: bool = False,
) -> dict[str, Any]:
    errors: list[str] = []
    off_by_default_ok: bool | None = None
    baseline_stdout: str | None = None

    if verify_off_by_default:
        try:
            plain = run_shell(
                rust,
                script,
                gc_stats=False,
                max_instructions=max_instructions,
                timeout=timeout,
                is_file=is_file,
            )
        except subprocess.TimeoutExpired:
            return {
                "scenario": name,
                "status": "fail",
                "errors": [f"off-by-default run timed out after {timeout}s"],
            }
        if plain.returncode != 0:
            errors.append(
                f"off-by-default run exited {plain.returncode}: {plain.stderr.strip()}"
            )
            off_by_default_ok = False
        elif plain.stderr:
            errors.append(
                f"telemetry must be off by default, but stderr was non-empty ({len(plain.stderr)} bytes): {plain.stderr.strip()!r}"
            )
            off_by_default_ok = False
        else:
            off_by_default_ok = True
            baseline_stdout = plain.stdout

    runs: list[dict[str, Any]] = []
    first_stdout: str | None = None
    for idx in range(repeats):
        try:
            proc = run_shell(
                rust,
                script,
                gc_stats=True,
                max_instructions=max_instructions,
                timeout=timeout,
                is_file=is_file,
            )
        except subprocess.TimeoutExpired:
            errors.append(f"repeat {idx + 1} timed out after {timeout}s")
            break
        if proc.returncode != 0:
            errors.append(
                f"repeat {idx + 1} exited {proc.returncode}: {proc.stderr.strip()}"
            )
            continue
        if first_stdout is None:
            first_stdout = proc.stdout
        if baseline_stdout is not None:
            rust_sem = semantic_lines(proc.stdout)
            base_sem = semantic_lines(baseline_stdout)
            if rust_sem or base_sem:
                if rust_sem != base_sem:
                    errors.append(
                        f"repeat {idx + 1}: --gc-stats altered semantic stdout compared to disabled run"
                    )
            elif proc.stdout != baseline_stdout:
                errors.append(
                    f"repeat {idx + 1}: --gc-stats altered stdout compared to disabled run"
                )
        try:
            stats = parse_gc_stats(proc.stderr)
            coverage = validate_gc_stats(stats)
        except TelemetryError as exc:
            errors.append(f"repeat {idx + 1}: {exc}")
            continue

        if stats["collections"] < expectations.get("min_collections", 0):
            errors.append(
                f"repeat {idx + 1}: collections ({stats['collections']}) < expected minimum ({expectations['min_collections']})"
            )
        if stats["eden"] < expectations.get("min_eden", 0):
            errors.append(
                f"repeat {idx + 1}: eden ({stats['eden']}) < expected minimum ({expectations['min_eden']})"
            )
        if stats["full"] < expectations.get("min_full", 0):
            errors.append(
                f"repeat {idx + 1}: full ({stats['full']}) < expected minimum ({expectations['min_full']})"
            )
        if stats["ephemeron_marks"] < expectations.get("min_ephemeron_marks", 0):
            errors.append(
                f"repeat {idx + 1}: ephemeron_marks ({stats['ephemeron_marks']}) < expected minimum ({expectations['min_ephemeron_marks']})"
            )
        if stats["weak_refs_cleared"] < expectations.get("min_weak_refs_cleared", 0):
            errors.append(
                f"repeat {idx + 1}: weak_refs_cleared ({stats['weak_refs_cleared']}) < expected minimum ({expectations['min_weak_refs_cleared']})"
            )
        if expectations.get("expect_heap_stable") and "stable=true" not in proc.stdout:
            errors.append(
                f"repeat {idx + 1}: expected stable=true in heap line, got {proc.stdout.strip()!r}"
            )
        if require_untruncated and not coverage["untruncated"]:
            errors.append(
                f"repeat {idx + 1}: truncated pause coverage {coverage['pause_samples']}/{coverage['collections']}"
            )

        runs.append(
            {
                "repeat": idx + 1,
                "raw_events": {
                    "collections": stats["collections"],
                    "eden": stats["eden"],
                    "full": stats["full"],
                    "pause_samples": stats["pause_samples"],
                    "eden_pause_samples": stats["eden_pause_samples"],
                    "full_pause_samples": stats["full_pause_samples"],
                    "allocated_cells": stats["allocated_cells"],
                    "freed_cells": stats["freed_cells"],
                    "promoted_cells": stats["promoted_cells"],
                    "weaks_cleared": stats["weaks_cleared"],
                    "weak_refs_cleared": stats["weak_refs_cleared"],
                    "ephemeron_marks": stats["ephemeron_marks"],
                    "stale_edges": stats["stale_edges"],
                },
                "live_set": {
                    "live_cells": stats["live_cells"],
                    "young_cells": stats["young_cells"],
                    "old_cells": stats["old_cells"],
                    "roots": stats["roots"],
                    "live_bytes": stats["live_bytes"],
                    "peak_live_cells": stats["peak_live_cells"],
                    "peak_live_bytes": stats["peak_live_bytes"],
                    "allocated_bytes": stats["allocated_bytes"],
                    "freed_bytes": stats["freed_bytes"],
                },
                "percentiles_ns": {
                    "combined": {
                        "total": stats["pause_total_ns"],
                        "min": stats["pause_min_ns"],
                        "mean": stats["pause_mean_ns"],
                        "p50": stats["pause_p50_ns"],
                        "p95": stats["pause_p95_ns"],
                        "p99": stats["pause_p99_ns"],
                        "max": stats["pause_max_ns"],
                    },
                    "eden": {
                        "total": stats["eden_pause_total_ns"],
                        "p50": stats["eden_pause_p50_ns"],
                        "p95": stats["eden_pause_p95_ns"],
                        "p99": stats["eden_pause_p99_ns"],
                        "max": stats["eden_pause_max_ns"],
                    },
                    "full": {
                        "total": stats["full_pause_total_ns"],
                        "p50": stats["full_pause_p50_ns"],
                        "p95": stats["full_pause_p95_ns"],
                        "p99": stats["full_pause_p99_ns"],
                        "max": stats["full_pause_max_ns"],
                    },
                },
                "coverage": coverage,
                "stats": stats,
            }
        )

    native_parity: str = "skipped"
    if native is not None and first_stdout is not None:
        try:
            nat = run_native_shell(native, script, timeout=timeout, is_file=is_file)
        except subprocess.TimeoutExpired:
            native_parity = "timeout"
            errors.append(f"native run timed out after {timeout}s")
        else:
            if nat.returncode != 0:
                native_parity = f"native-exit-{nat.returncode}"
                detail = (nat.stderr or nat.stdout).strip()
                errors.append(
                    f"native shell exited {nat.returncode}: {detail}"
                )
            else:
                rust_sem = semantic_lines(first_stdout)
                nat_sem = semantic_lines(nat.stdout)
                if rust_sem and nat_sem:
                    if rust_sem == nat_sem:
                        native_parity = "match"
                    else:
                        native_parity = "mismatch"
                        errors.append(
                            f"semantic mismatch vs native: rust={rust_sem!r} native={nat_sem!r}"
                        )
                elif first_stdout == nat.stdout:
                    native_parity = "match"
                else:
                    native_parity = "mismatch"
                    errors.append(
                        f"stdout mismatch vs native: rust={first_stdout.strip()!r} native={nat.stdout.strip()!r}"
                    )

    if len(runs) > 1:
        ref = runs[0]["live_set"]
        for entry in runs[1:]:
            for key in ("live_cells", "roots"):
                if entry["live_set"][key] != ref[key]:
                    errors.append(
                        f"repeat {entry['repeat']}: {key} drifted ({entry['live_set'][key]} != {ref[key]})"
                    )
            byte_delta = abs(entry["live_set"]["live_bytes"] - ref["live_bytes"])
            if byte_delta > 256:
                errors.append(
                    f"repeat {entry['repeat']}: live_bytes drifted by {byte_delta} B ({entry['live_set']['live_bytes']} vs {ref['live_bytes']})"
                )

    summary = runs[-1] if runs else None
    return {
        "scenario": name,
        "status": "pass" if not errors and len(runs) == repeats else "fail",
        "repeats": len(runs),
        "off_by_default_verified": off_by_default_ok,
        "native_parity": native_parity,
        "summary": summary,
        "runs": runs,
        "errors": errors,
    }


def validate_cli_options(options: argparse.Namespace) -> list[str]:
    """Validate CLI inputs; returns list of configuration error strings."""
    errors: list[str] = []
    if options.waves <= 0:
        errors.append("--waves must be a positive integer")
    if options.target_collections <= 0:
        errors.append("--target-collections must be a positive integer")
    if options.repeats <= 0:
        errors.append("--repeats must be a positive integer")
    if options.timeout <= 0:
        errors.append("--timeout must be a positive integer")
    if options.max_instructions <= 0:
        errors.append("--max-instructions must be a positive integer")

    if not options.rust:
        errors.append("--rust or PARITY_RUST_SHELL must name the Rust jsc binary")
    else:
        rust_path = pathlib.Path(options.rust)
        if not rust_path.is_file():
            errors.append(f"Rust shell not found: {options.rust}")
        elif not os.access(rust_path, os.X_OK):
            errors.append(f"Rust shell is not executable: {options.rust}")

    if options.native:
        native_path = pathlib.Path(options.native)
        if not native_path.is_file():
            errors.append(f"native shell not found: {options.native}")
        elif not os.access(native_path, os.X_OK):
            errors.append(f"native shell is not executable: {options.native}")
        elif options.rust and pathlib.Path(options.rust).is_file():
            if os.path.samefile(options.rust, options.native):
                errors.append("native and Rust shells must be distinct")

    if options.script:
        script_path = pathlib.Path(options.script)
        if not script_path.is_file():
            errors.append(f"custom script not found: {options.script}")
        else:
            try:
                content = script_path.read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError) as exc:
                errors.append(f"cannot read custom script {options.script}: {exc}")
            else:
                if not content.strip():
                    errors.append(f"custom script is empty: {options.script}")

    if options.scenario:
        for name in options.scenario:
            if name not in DEFAULT_SCENARIOS:
                errors.append(
                    f"unknown scenario {name!r}; expected one of {', '.join(DEFAULT_SCENARIOS)}"
                )

    return errors


def write_tsv(path: str, results: list[dict[str, Any]]) -> None:
    columns = (
        "scenario",
        "status",
        "repeats",
        "off_by_default",
        "native_parity",
        "collections",
        "eden",
        "full",
        "pause_samples",
        "untruncated",
        "coverage_ratio",
        "live_cells",
        "young_cells",
        "old_cells",
        "roots",
        "live_bytes",
        "peak_live_cells",
        "peak_live_bytes",
        "freed_cells",
        "freed_bytes",
        "weaks_cleared",
        "weak_refs_cleared",
        "ephemeron_marks",
        "stale_edges",
        "pause_total_ns",
        "pause_min_ns",
        "pause_mean_ns",
        "pause_p50_ns",
        "pause_p95_ns",
        "pause_p99_ns",
        "pause_max_ns",
        "eden_pause_p50_ns",
        "eden_pause_p95_ns",
        "eden_pause_p99_ns",
        "eden_pause_max_ns",
        "full_pause_p50_ns",
        "full_pause_p95_ns",
        "full_pause_p99_ns",
        "full_pause_max_ns",
    )
    with open(path, "w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=columns, delimiter="\t", lineterminator="\n")
        writer.writeheader()
        for row in results:
            summary = row.get("summary") or {}
            stats = summary.get("stats") or {}
            cov = summary.get("coverage") or {}
            writer.writerow(
                {
                    "scenario": row["scenario"],
                    "status": row["status"],
                    "repeats": row["repeats"],
                    "off_by_default": row["off_by_default_verified"],
                    "native_parity": row["native_parity"],
                    "untruncated": cov.get("untruncated", ""),
                    "coverage_ratio": cov.get("coverage_ratio", ""),
                    **{col: stats.get(col, "") for col in columns[5:] if col not in ("untruncated", "coverage_ratio")},
                }
            )


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Repeatable opt-in GC stress and telemetry driver for jsc --gc-stats."
    )
    parser.add_argument(
        "--rust",
        default=os.environ.get("PARITY_RUST_SHELL", ""),
        help="path to the Rust jsc shell binary",
    )
    parser.add_argument(
        "--native",
        default="",
        help="optional path to native C++ jsc shell for semantic parity verification",
    )
    parser.add_argument(
        "--scenario",
        action="append",
        default=[],
        help=f"scenario to run (repeatable; choices: {', '.join(DEFAULT_SCENARIOS)})",
    )
    parser.add_argument(
        "--script",
        default="",
        help="optional custom JS file to measure instead of built-in scenarios",
    )
    parser.add_argument(
        "--waves",
        type=int,
        default=6,
        help="waves for churn/retained-root scenarios (default: 6)",
    )
    parser.add_argument(
        "--target-collections",
        type=int,
        default=1000,
        help="target collections for collections_1000 scenario (default: 1000)",
    )
    parser.add_argument(
        "--repeats",
        type=int,
        default=1,
        help="measured repeats per scenario (default: 1)",
    )
    parser.add_argument(
        "--max-instructions",
        type=int,
        default=50_000_000,
        help="instruction budget passed to jsc --max-instructions (default: 50000000)",
    )
    parser.add_argument(
        "--timeout",
        type=int,
        default=60,
        help="per-invocation timeout in seconds (default: 60)",
    )
    parser.add_argument(
        "--skip-off-check",
        action="store_true",
        help="skip the baseline invocation without --gc-stats",
    )
    parser.add_argument(
        "--allow-truncated",
        action="store_true",
        help="report truncated pause coverage without failing exit status",
    )
    parser.add_argument(
        "--list-scenarios",
        action="store_true",
        help="list built-in scenarios and exit",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="run the built-in unit/mock self-test suite and exit",
    )
    parser.add_argument("--json", default="", help="write JSON report to PATH")
    parser.add_argument("--tsv", default="", help="write TSV summary to PATH")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    options = parser.parse_args(argv)

    if options.list_scenarios:
        for name in DEFAULT_SCENARIOS:
            print(name)
        return 0

    if options.self_test:
        selftest = HERE / "gc_telemetry_selftest.py"
        if not selftest.is_file():
            print(f"gc_telemetry: missing self-test script: {selftest}", file=sys.stderr)
            return 2
        proc = subprocess.run([sys.executable, str(selftest)], check=False)
        return proc.returncode

    config_errors = validate_cli_options(options)
    if config_errors:
        for err in config_errors:
            print(f"gc_telemetry: {err}", file=sys.stderr)
        return 2

    native = options.native or None
    results: list[dict[str, Any]] = []
    if options.script:
        results.append(
            run_scenario(
                name=pathlib.Path(options.script).name,
                script=options.script,
                expectations={},
                rust=options.rust,
                native=native,
                repeats=options.repeats,
                max_instructions=options.max_instructions,
                timeout=options.timeout,
                verify_off_by_default=not options.skip_off_check,
                require_untruncated=not options.allow_truncated,
                is_file=True,
            )
        )
    else:
        selected = options.scenario or list(DEFAULT_SCENARIOS)
        for name in selected:
            script, expectations = build_scenario_script(
                name, options.waves, options.target_collections
            )
            results.append(
                run_scenario(
                    name=name,
                    script=script,
                    expectations=expectations,
                    rust=options.rust,
                    native=native,
                    repeats=options.repeats,
                    max_instructions=options.max_instructions,
                    timeout=options.timeout,
                    verify_off_by_default=not options.skip_off_check,
                    require_untruncated=not options.allow_truncated,
                )
            )

    for row in results:
        summary = row.get("summary")
        if summary:
            st = summary["stats"]
            cov = summary["coverage"]
            cov_tag = (
                f"untruncated({cov['pause_samples']}/{cov['collections']})"
                if cov["untruncated"]
                else f"TRUNCATED({cov['pause_samples']}/{cov['collections']},{cov['coverage_ratio']:.4f})"
            )
            print(
                f"{row['scenario']}: status={row['status']} off_by_default={row['off_by_default_verified']} "
                f"native={row['native_parity']} collections={st['collections']} (eden={st['eden']} full={st['full']}) "
                f"coverage={cov_tag} live_cells={st['live_cells']} roots={st['roots']} "
                f"live_bytes={st['live_bytes']} peak_live_bytes={st['peak_live_bytes']} "
                f"freed_bytes={st['freed_bytes']} weak_refs_cleared={st['weak_refs_cleared']} "
                f"pause_ns[min={st['pause_min_ns']} mean={st['pause_mean_ns']} "
                f"p50={st['pause_p50_ns']} p95={st['pause_p95_ns']} p99={st['pause_p99_ns']} max={st['pause_max_ns']}]"
            )
        else:
            print(f"{row['scenario']}: status={row['status']} errors={row['errors']}")
        for err in row["errors"]:
            print(f"  ERROR: {err}", file=sys.stderr)

    payload = {
        "kind": "gc-telemetry-driver",
        "rust": options.rust,
        "native": native,
        "waves": options.waves,
        "target_collections": options.target_collections,
        "repeats": options.repeats,
        "verify_off_by_default": not options.skip_off_check,
        "results": results,
    }
    if options.json:
        pathlib.Path(options.json).write_text(
            json.dumps(payload, indent=2) + "\n", encoding="utf-8"
        )
    if options.tsv:
        write_tsv(options.tsv, results)

    all_ok = all(row["status"] == "pass" for row in results)
    return 0 if all_ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
