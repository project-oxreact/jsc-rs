# SPDX-License-Identifier: BSD-3-Clause
"""Protocol tests for bench.py. No WebKit checkout or Rust build required."""
import argparse
import io
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

import bench


class RetainedTests(unittest.TestCase):
    def test_partial_cycle_and_argument_positions(self):
        for n, expected in enumerate((17, 90, 2520, 43820)):
            primitive = bench.workload("primitive", n, 17)
            callback = bench.workload("callback", n, 17)
            self.assertEqual((primitive["checksum"], primitive["callbacks"]), (expected, 0))
            self.assertEqual((callback["checksum"], callback["callbacks"]), (expected, 17))
            self.assertIn(f'host({",".join("abc"[:n])})', callback["source"])
            self.assertNotIn("host", primitive["source"])

    def test_counts_are_positive_and_exact(self):
        for invalid in ("0", "-1", str(2**31)):
            with self.assertRaises(argparse.ArgumentTypeError):
                bench.count(invalid)
        self.assertLess(bench.workload("callback", 3, 2**31 - 1)["checksum"], 2**53)

    def test_only_measured_samples_survive(self):
        case = bench.workload("callback", 1, 1)
        rows = "0\t0\t2\t1\n1\t0\t2\t1\n2\t123\t2\t1\n3\t456\t2\t1\n"
        self.assertEqual(bench.validate(rows, case, 2, 2), [123, 456])

    def test_bad_runs_never_become_samples(self):
        case = bench.workload("callback", 1, 1)
        warm = "0\t0\t2\t1\n"
        timed = "1\t5\t2\t1\n"
        for rows in (
            "", warm, warm + timed * 2, timed + warm,
            "0\t1\t2\t1\n" + timed,  # timed warmup
            "0\t0\t3\t1\n" + timed,  # bad warmup checksum
            warm + "1\t0\t2\t1\n",   # missing duration
            warm + "1\t5\t1\t1\n",   # bad measured checksum
            warm + "1\t5\t2\t0\n",   # missing callback
            warm + "1\t5\t2\t2\n",   # replayed callback
        ):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                bench.validate(rows, case, 1, 1)

    def test_process_failures_are_recorded(self):
        opts = argparse.Namespace(calls=1, warmups=1, rounds=1, timeout=1)
        case = bench.workload("primitive", 0, 1)
        output = b"0\t0\t1\t0\n1\t5\t1\t0\n"
        for response in (
            subprocess.CompletedProcess([], 1, output, b""),
            subprocess.CompletedProcess([], 0, output, b"unexpected"),
            subprocess.TimeoutExpired([], 1, output=output),
        ):
            log = io.StringIO()
            with patch.object(bench.subprocess, "run", side_effect=[response]):
                result = bench.run_host(Path("native"), case, opts, {}, 0, 0, log)
            self.assertEqual(json.loads(log.getvalue()), result)
            self.assertIn("error", result)
            self.assertNotIn("timed_ns", result)
            self.assertEqual(result["stdout"], output.decode())


if __name__ == "__main__":
    unittest.main()
