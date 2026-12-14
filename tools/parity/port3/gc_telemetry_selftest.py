#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Self-test suite for tools/parity/port3/gc_telemetry.py.

Uses temporary mock shell executables so no engine build is required. Covers:
- gc-stats parsing, raw event counts, percentiles, and coverage calculation
- malformed, duplicate, missing, non-integer, and invariant-violating inputs
- truncated event coverage detection vs untruncated 1,000-collection verification
- off-by-default verification (clean silent disabled path vs accidental stderr leak)
- CLI validation for missing/invalid shell paths, flags, scenarios, and scripts
- end-to-end JSON and TSV emission
"""

from __future__ import annotations

import json
import os
import pathlib
import stat
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import gc_telemetry  # noqa: E402


def valid_stats_dict(**overrides: int) -> dict[str, int]:
    base = {
        "collections": 1000,
        "eden": 900,
        "full": 100,
        "pause_samples": 1000,
        "eden_pause_samples": 900,
        "full_pause_samples": 100,
        "live_cells": 2100,
        "young_cells": 10,
        "old_cells": 2090,
        "roots": 180,
        "live_bytes": 1_100_000,
        "peak_live_cells": 2500,
        "peak_live_bytes": 1_300_000,
        "allocated_cells": 5000,
        "allocated_bytes": 2_500_000,
        "freed_cells": 2900,
        "freed_bytes": 1_400_000,
        "promoted_cells": 2200,
        "weaks_cleared": 0,
        "weak_refs_cleared": 0,
        "ephemeron_marks": 5,
        "stale_edges": 0,
        "pause_total_ns": 50_000_000,
        "pause_min_ns": 5_000,
        "pause_mean_ns": 50_000,
        "pause_p50_ns": 32_768,
        "pause_p95_ns": 262_144,
        "pause_p99_ns": 524_288,
        "pause_max_ns": 600_000,
        "eden_pause_total_ns": 20_000_000,
        "eden_pause_p50_ns": 16_384,
        "eden_pause_p95_ns": 65_536,
        "eden_pause_p99_ns": 131_072,
        "eden_pause_max_ns": 150_000,
        "full_pause_total_ns": 30_000_000,
        "full_pause_p50_ns": 262_144,
        "full_pause_p95_ns": 524_288,
        "full_pause_p99_ns": 600_000,
        "full_pause_max_ns": 600_000,
    }
    base.update(overrides)
    return base


def format_stats_line(stats: dict[str, int]) -> str:
    tokens = " ".join(f"{k}={v}" for k, v in stats.items())
    return f"gc-stats: {tokens}\n"


def write_executable(path: pathlib.Path, source: str) -> pathlib.Path:
    path.write_text(source, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return path


class GcTelemetrySelfTest(unittest.TestCase):
    def test_parse_and_validate_untruncated_1000(self) -> None:
        stats = valid_stats_dict()
        parsed = gc_telemetry.parse_gc_stats(format_stats_line(stats))
        self.assertEqual(parsed, stats)
        cov = gc_telemetry.validate_gc_stats(parsed)
        self.assertTrue(cov["untruncated"])
        self.assertEqual(cov["collections"], 1000)
        self.assertEqual(cov["pause_samples"], 1000)
        self.assertEqual(cov["coverage_ratio"], 1.0)

        separated = valid_stats_dict(weaks_cleared=2, weak_refs_cleared=7)
        parsed_sep = gc_telemetry.parse_gc_stats(format_stats_line(separated))
        self.assertEqual(parsed_sep["weaks_cleared"], 2)
        self.assertEqual(parsed_sep["weak_refs_cleared"], 7)

    def test_rejects_malformed_and_missing_gc_stats(self) -> None:
        good = format_stats_line(valid_stats_dict())
        bad_inputs = [
            "",
            "some unrelated stderr line\n",
            "gc-stats: \n",
            good + good,
            "gc-stats: collections=10 malformed_token\n",
            "gc-stats: =10\n",
            "gc-stats: collections=10 collections=10\n",
            "gc-stats: collections=-1\n",
            "gc-stats: collections=12.5\n",
            "gc-stats: collections=abc\n",
            "gc-stats: collections=10 eden=5 full=5\n",  # missing required fields
        ]
        for text in bad_inputs:
            with self.subTest(text=text[:60]):
                with self.assertRaises(gc_telemetry.TelemetryError):
                    gc_telemetry.parse_gc_stats(text)

    def test_rejects_invariant_violations(self) -> None:
        bad_cases = [
            {"collections": 999},  # collections != eden + full
            {"pause_samples": 1001},  # samples > collections
            {"eden_pause_samples": 901, "pause_samples": 1001},
            {"pause_samples": 999, "eden_pause_samples": 900, "full_pause_samples": 100},
            {"young_cells": 999},  # live_cells != young + old
            {"peak_live_cells": 100},  # peak < live
            {"peak_live_bytes": 100},  # peak < live
            {"allocated_cells": 100},  # allocated < freed
            {"allocated_bytes": 100},  # allocated < freed
            {"stale_edges": 1},
            {"eden_pause_total_ns": 1},  # eden + full != total
            {"pause_min_ns": 999_999},  # min > mean
            {"pause_p95_ns": 10},  # p95 < p50
            {"eden_pause_p99_ns": 999_999},  # eden p99 > eden max
            {"full_pause_p50_ns": 999_999},  # full p50 > full max
            {
                "collections": 0,
                "eden": 0,
                "full": 0,
                "pause_samples": 0,
                "eden_pause_samples": 0,
                "full_pause_samples": 0,
                "pause_total_ns": 10,
                "eden_pause_total_ns": 10,
                "full_pause_total_ns": 0,
                "pause_min_ns": 10,
                "pause_mean_ns": 10,
                "pause_p50_ns": 10,
                "pause_p95_ns": 10,
                "pause_p99_ns": 10,
                "pause_max_ns": 10,
                "eden_pause_p50_ns": 10,
                "eden_pause_p95_ns": 10,
                "eden_pause_p99_ns": 10,
                "eden_pause_max_ns": 10,
                "full_pause_p50_ns": 0,
                "full_pause_p95_ns": 0,
                "full_pause_p99_ns": 0,
                "full_pause_max_ns": 0,
            },
        ]
        for overrides in bad_cases:
            with self.subTest(overrides=overrides):
                with self.assertRaises(gc_telemetry.TelemetryError):
                    gc_telemetry.validate_gc_stats(valid_stats_dict(**overrides))

    def test_detects_and_reports_truncated_coverage(self) -> None:
        truncated = valid_stats_dict(
            collections=1000,
            eden=900,
            full=100,
            pause_samples=500,
            eden_pause_samples=450,
            full_pause_samples=50,
        )
        cov = gc_telemetry.validate_gc_stats(truncated)
        self.assertFalse(cov["untruncated"])
        self.assertEqual(cov["pause_samples"], 500)
        self.assertEqual(cov["collections"], 1000)
        self.assertAlmostEqual(cov["coverage_ratio"], 0.5)

    def test_cli_validation_rejects_bad_and_missing_inputs(self) -> None:
        with tempfile.TemporaryDirectory(prefix="gc-tel-cli-") as tmp:
            root = pathlib.Path(tmp)
            mock_bin = write_executable(root / "mock_jsc", "#!/bin/sh\nexit 0\n")
            empty_script = root / "empty.js"
            empty_script.write_text("   \n", encoding="utf-8")

            bad_argvs = [
                [],  # missing --rust
                ["--rust", str(root / "nonexistent")],
                ["--rust", str(mock_bin), "--native", str(root / "missing_native")],
                ["--rust", str(mock_bin), "--native", str(mock_bin)],  # samefile
                ["--rust", str(mock_bin), "--scenario", "does_not_exist"],
                ["--rust", str(mock_bin), "--waves", "0"],
                ["--rust", str(mock_bin), "--target-collections", "0"],
                ["--rust", str(mock_bin), "--repeats", "0"],
                ["--rust", str(mock_bin), "--timeout", "0"],
                ["--rust", str(mock_bin), "--max-instructions", "0"],
                ["--rust", str(mock_bin), "--script", str(root / "missing.js")],
                ["--rust", str(mock_bin), "--script", str(empty_script)],
            ]
            for argv in bad_argvs:
                with self.subTest(argv=argv):
                    rc = gc_telemetry.main(argv)
                    self.assertEqual(rc, 2)

    def test_mock_shell_end_to_end_off_by_default_and_truncation_reporting(self) -> None:
        with tempfile.TemporaryDirectory(prefix="gc-tel-e2e-") as tmp:
            root = pathlib.Path(tmp)
            good_line = format_stats_line(valid_stats_dict())
            trunc_line = format_stats_line(
                valid_stats_dict(
                    pause_samples=500,
                    eden_pause_samples=450,
                    full_pause_samples=50,
                )
            )

            # 1. Well-behaved mock shell: silent without --gc-stats, valid line with --gc-stats.
            mock_rust = write_executable(
                root / "mock_rust",
                f"""#!{sys.executable}
import sys
gc_stats = "--gc-stats" in sys.argv
print("SEMANTIC scenario=collections_1000 target=1000 retained=16 checksum=42")
print("HEAP first=1000 last=1000 stable=true")
if gc_stats:
    sys.stderr.write({good_line!r})
""",
            )
            mock_native = write_executable(
                root / "mock_native",
                f"""#!{sys.executable}
print("SEMANTIC scenario=collections_1000 target=1000 retained=16 checksum=42")
print("HEAP first=2000 last=2000 stable=true")
""",
            )
            json_out = root / "out.json"
            tsv_out = root / "out.tsv"
            rc = gc_telemetry.main(
                [
                    "--rust",
                    str(mock_rust),
                    "--native",
                    str(mock_native),
                    "--scenario",
                    "collections_1000",
                    "--repeats",
                    "2",
                    "--json",
                    str(json_out),
                    "--tsv",
                    str(tsv_out),
                ]
            )
            self.assertEqual(rc, 0)
            report = json.loads(json_out.read_text(encoding="utf-8"))
            self.assertEqual(report["kind"], "gc-telemetry-driver")
            self.assertEqual(len(report["results"]), 1)
            row = report["results"][0]
            self.assertEqual(row["status"], "pass")
            self.assertTrue(row["off_by_default_verified"])
            self.assertEqual(row["native_parity"], "match")
            self.assertTrue(row["summary"]["coverage"]["untruncated"])
            self.assertEqual(row["summary"]["raw_events"]["collections"], 1000)
            self.assertIn("collections_1000\tpass\t2\tTrue\tmatch\t1000", tsv_out.read_text(encoding="utf-8"))

            # 2. Leaky mock shell that emits stderr even without --gc-stats must fail.
            leaky_rust = write_executable(
                root / "leaky_rust",
                f"""#!{sys.executable}
import sys
print("SEMANTIC scenario=collections_1000 target=1000 retained=16 checksum=42")
sys.stderr.write({good_line!r})
""",
            )
            rc_leaky = gc_telemetry.main(
                ["--rust", str(leaky_rust), "--scenario", "collections_1000"]
            )
            self.assertEqual(rc_leaky, 1)

            # 3. Truncated mock shell fails by default, passes with --allow-truncated while reporting coverage.
            trunc_rust = write_executable(
                root / "trunc_rust",
                f"""#!{sys.executable}
import sys
print("SEMANTIC scenario=collections_1000 target=1000 retained=16 checksum=42")
if "--gc-stats" in sys.argv:
    sys.stderr.write({trunc_line!r})
""",
            )
            self.assertEqual(
                gc_telemetry.main(
                    ["--rust", str(trunc_rust), "--scenario", "collections_1000"]
                ),
                1,
            )
            trunc_json = root / "trunc.json"
            self.assertEqual(
                gc_telemetry.main(
                    [
                        "--rust",
                        str(trunc_rust),
                        "--scenario",
                        "collections_1000",
                        "--allow-truncated",
                        "--json",
                        str(trunc_json),
                    ]
                ),
                0,
            )
            trunc_report = json.loads(trunc_json.read_text(encoding="utf-8"))
            self.assertFalse(trunc_report["results"][0]["summary"]["coverage"]["untruncated"])
            self.assertAlmostEqual(
                trunc_report["results"][0]["summary"]["coverage"]["coverage_ratio"], 0.5
            )


if __name__ == "__main__":
    unittest.main()
