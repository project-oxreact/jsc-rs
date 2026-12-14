# SPDX-License-Identifier: BSD-3-Clause
"""Run disjoint Temporal batches with the pinned port3 harness in fresh processes."""
import collections
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, "tools/parity/port3")
import runner

checkout = os.environ["WEBKIT_SOURCE"]
native = os.environ["NATIVE_JSC_BIN"]
rust, directory, *filters = sys.argv[1:]
out = Path(directory)
out.mkdir(exist_ok=True, parents=True)
store = runner.BlobStore(checkout)
root = "JSTests/test262/"
paths = subprocess.check_output(["git", "-C", checkout, "ls-tree", "-r", "--name-only",
                                 runner.PIN, *[root + "test/" + suffix for suffix in
                                 ("built-ins/Temporal", "intl402/Temporal", "intl402/DateTimeFormat")]],
                                text=True).splitlines()
paths = [p.removeprefix(root) for p in paths if "/Temporal/" in p or
         re.search("temporal|plaindate|plaintime|monthday|yearmonth|instant|zoneddatetime|dangi", p, re.I)]
# Feature-tagged cases also exercise Date, DurationFormat and range
# formatting outside the Temporal trees, sometimes with generic filenames.
tagged = subprocess.check_output([
    "git", "-C", checkout, "grep", "--threads=1", "-l", "-E", "features:.*Temporal|^[[:space:]]*-[[:space:]]*Temporal",
    runner.PIN, "--", root + "test/",
], text=True).splitlines()
paths = sorted(set(paths).union(p.split(":" + root, 1)[1] for p in tagged))
if filters:
    paths = [p for p in paths if any(re.search(f, p) for f in filters)]
assert paths and len(paths) == len(set(paths))
store.prefetch_harness()


def prefetched(cases):
    # Keep sources in the runner's bounded cache until their paired run.
    for start in range(0, len(cases), 256):
        chunk = cases[start:start + 256]
        store.prefetch_cases(chunk)
        yield from chunk


def batch(path):
    if "/Now/" in path:
        return "clock"
    if "/toLocaleString/" in path or "/DateTimeFormat/" in path:
        return "locale"
    if re.search("prop-desc|builtin|length.js|extensible|prototype.js|name.js|toStringTag", path.split("/")[-1]):
        return "descriptors"
    if re.search("wrong-type|error|invalid|throw|reject|branding|not-a-constructor|out-of-range", path):
        return "errors"
    if re.search("/(add|subtract|since|until|round|total|compare)/", path):
        return "arithmetic"
    if "/prototype/" not in path:
        return "construction"
    return "conversion"


raw = runner.run_engine
streams = []


def record(*args, **kwargs):
    start = time.perf_counter_ns()
    data = raw(*args, **kwargs)
    streams.append(dict(data, wall_ns=time.perf_counter_ns()-start))
    return data


groups = collections.defaultdict(list)
for path in paths:
    groups[batch(path)].append(path)
totals = collections.Counter()
with tempfile.TemporaryDirectory(dir=os.environ["CARGO_TARGET_DIR"]) as tmp:
    work = Path(tmp)
    for exe in [native, rust]:
        assert runner.harness_control(exe, native, store, work, 15) is None
    runner.run_engine = record
    with (out / "status.tsv").open("w") as status:
        for group in sorted(groups):
            counts = collections.Counter()
            with (out / (group + ".jsonl")).open("w") as f:
                for path in prefetched(groups[group]):
                    streams.clear()
                    rows = runner.run_case(store, path, native, rust, work, 15, set())
                    assert len(streams) == 2 * len(rows), rows
                    for i, row in enumerate(rows):
                        counts[row["status"]] += 1
                        print(group, path, row["mode"], row["status"], json.dumps(row["detail"]),
                              sep="\t", file=status)
                        print(json.dumps(dict(row, native=streams[2*i], rust=streams[2*i+1])), file=f)
            status.flush()
            print(group, len(groups[group]), dict(counts), flush=True)
            totals.update(counts)
print("all", len(paths), dict(totals))
