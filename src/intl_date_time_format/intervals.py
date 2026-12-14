# SPDX-License-Identifier: BSD-3-Clause
"""Factor ICU interval layouts by resolved pattern and largest differing field."""
import json
import os
from pathlib import Path
import subprocess


def generate(ids, patterns):
    layouts = {}
    rows = []
    for column, locale in enumerate(ids):
        # Resolve each distinct pattern just once. Styles can be the same
        # pattern as an explicit skeleton. ICU derives intervals from it.
        keys = {}
        for key, values in sorted(patterns.items()):
            pattern = values[column].replace("\u202f", " ").replace("\u2009", " ")
            keys.setdefault(pattern, key)
            # Named zone intervals share their layout across z/v widths.
            if key[0] in "jHhmBsS" and "-" not in key:
                keys.setdefault(pattern + " z", key + "z")
        program = "const locale=" + json.dumps(locale) + ",keys=" + json.dumps(list(keys.values())) + ";"
        program += Path("intervals.js").read_text()
        result = subprocess.run([os.environ["NATIVE_JSC"], "-e", program], text=True, capture_output=True)
        if result.returncode:
            raise ValueError((locale, result.stdout[-300:], result.stderr[-300:]))
        output = result.stdout
        lines = output.splitlines()
        if len(lines) != len(keys):
            raise ValueError(locale)
        for (pattern, key), line in zip(keys.items(), lines):
            name, *templates = line.split("\t")
            if key != name or len(templates) not in (3, 6):
                raise ValueError((locale, key))
            indices = [str(layouts.setdefault(layout, len(layouts))) for layout in templates]
            rows.append(f"{column}\t{pattern}\t{','.join(indices)}")
    Path("intervals.tsv").write_text("\n".join(sorted(rows)) + "\n")
    Path("layouts.tsv").write_text("\n".join(layouts) + "\n")
