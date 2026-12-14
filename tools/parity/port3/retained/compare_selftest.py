# SPDX-License-Identifier: BSD-3-Clause
"""Pure protocol checks for compare.py."""

import unittest
import compare


class ComparisonTests(unittest.TestCase):
    def test_kit_oracles(self):
        checks = dict(add=2742, arithmetic=1016000, field=25316, array=3456)
        for case, checksum in checks.items():
            data = compare.case_for(case, 500 if case == "add" else 8)
            self.assertEqual(data["checksum"], checksum)
            self.assertEqual(data["callbacks"], 0)

    def test_unexpected_stderr_and_duplicate_keys(self):
        for text in ("segfault", "jsc-rs calls=1 calls=2", "jsc-rs calls=-1"):
            with self.assertRaises(ValueError):
                compare.counters(text)
        with self.assertRaises(ValueError):
            compare.verify("bridge", {}, "timed", 8, 1, {"calls": 1})

    def test_callbacks_and_lookup_counts_must_agree(self):
        case = compare.case_for("callback/3", 8)
        data = dict(setup_ns=1, evaluate_ns=1, consume_ns=1, begins=1, calls=16, arguments=48,
                    direct_lookup_ns=1, direct_convert_ns=1, queue_ns=1, import_ns=1,
                    export_ns=1, execution_ns=1,
                    direct=16, fallback=0, failures=0, yields=16, resumes=16,
                    root_hits=32, primitive_imports=64, throws=0)
        compare.verify("bridge", case, "profile", 8, 2, data)
        for counter in data:
            changed = data.copy()
            del changed[counter]
            with self.subTest(counter=counter), self.assertRaises(ValueError):
                compare.verify("bridge", case, "profile", 8, 2, changed)


if __name__ == "__main__":
    unittest.main()
