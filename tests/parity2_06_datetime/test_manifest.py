# SPDX-License-Identifier: BSD-3-Clause
"""Offline controls for verify.py. Never modify the source tables."""
from pathlib import Path
import os
import tempfile
import unittest

from verify import PINS, ROOT, check_license, compare_tables, inventory


class Manifest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir=os.environ["CARGO_TARGET_DIR"])
        self.addCleanup(tmp.cleanup)
        self.copy = Path(tmp.name)
        for name in inventory(ROOT):
            file = self.copy / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes((ROOT / name).read_bytes())

    def test_identical(self):
        check_license(ROOT / PINS["license"])
        compare_tables(ROOT, self.copy)

    def test_changed_bytes_and_diff(self):
        name = "src/interpreter/object/intl/duration/data.tsv"
        table = self.copy / name
        # Leave valid text, and preserve line count. A normalized comparison
        # must not let a changed space or digit through.
        table.write_bytes(table.read_bytes().replace(b"\t", b" \t", 1))
        with self.assertRaisesRegex(ValueError, "regeneration mismatch"):
            compare_tables(ROOT, self.copy, self.copy)
        self.assertIn(name, (self.copy / "regeneration.diff").read_text())

    def test_missing_and_unlisted(self):
        table = self.copy / "src/intl/services/keyword_aliases.tsv"
        table.rename(table.with_name("extra.tsv"))
        with self.assertRaisesRegex(ValueError, "inventory mismatch"):
            compare_tables(ROOT, self.copy)

    def test_changed_license(self):
        path = self.copy / "license"
        path.write_text("SPDX-License-Identifier: Unicode-3.0\n")
        with self.assertRaisesRegex(ValueError, "license bytes changed"):
            check_license(path)


if __name__ == "__main__":
    unittest.main()
