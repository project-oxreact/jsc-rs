# SPDX-License-Identifier: BSD-3-Clause
"""Replay both complete partial-date built-in suites, their projections and parser controls."""
from collections import Counter
import csv
import json
import os
from pathlib import Path
import subprocess as sp
import sys

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / "trace"))
from corpus import PIN

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
webkit = os.environ["WEBKIT_SOURCE"]
native = os.environ["NATIVE_JSC_BIN"]
rust = Path(os.environ["CARGO_TARGET_DIR"]) / "release" / "jsc"
root = "JSTests/test262/"
paths = sp.check_output(["git", "-C", webkit, "ls-tree", "-r", "--name-only", PIN,
                         root + "test/built-ins/Temporal"], text=True).splitlines()
partial = [p.removeprefix(root) for p in paths if
           any(f"/Temporal/{t}/" in p for t in ("PlainYearMonth", "PlainMonthDay"))]
projection = [p.removeprefix(root) for p in paths if
              any(f"/to{t}/" in p for t in ("PlainYearMonth", "PlainMonthDay"))]
syntax = (here.parent / "trace" / "paths.txt").read_text().splitlines()
assert (len(partial), len(projection), len(syntax)) == (710, 15, 58)
paths = syntax + partial + projection
assert len(set(paths)) == len(paths)
sp.run([sys.executable, "-B", "tools/parity/port3/runner.py", "--native", native, "--rust", rust,
        "--webkit", webkit, "--workers", "1", "--paths", *paths,
        "--out", out / "runner.tsv", "--json", out / "runner.json"], check=True)
data = json.loads((out / "runner.json").read_text())
rows = data["rows"]
assert data["pin"] == PIN and not data["excluded_features"]
assert set(row["path"] for row in rows) == set(paths)
with (out / "test262.jsonl").open("w") as f:
    for row in rows:
        print(json.dumps(row, separators=(",", ":")), file=f)
with (out / "backlog.tsv").open("w") as f:
    sp.run([sys.executable, "-B", here.parent / "replay.py", rust],
           env=dict(os.environ, NATIVE_JSC=native), stdout=f, check=True)
with (out / "backlog.tsv").open() as f:
    backlog = list(csv.DictReader(f, delimiter="\t"))
for group, cases in [("language", syntax), ("partial", partial), ("projection", projection)]:
    selected = [r for r in rows if r["path"] in cases]
    print(group, len(cases), len(selected), dict(Counter(r["status"] for r in selected)))
print("Backlog", dict(Counter(r["owner"] for r in backlog)))
assert all(r["owner"] == "-" or "/intl402/" in r["path"] for r in backlog)
assert len(rows) == 1558
for r in rows:
    if r["status"] == "pass":
        continue
    # Record, then verify independently in verify.py, the pinned host's
    # identical extreme-year failure in each mode. Never count it as a pass.
    assert r["status"] == "both-fail" and r["path"].endswith(
        "/PlainMonthDay/from/iso-year-used-only-for-overflow.js"), r

# Repeat the built-in cases via ScriptBindings.
sys.path.insert(0, "tools/parity/port3")
from runner import BlobStore, assemble, parse_metadata

store = BlobStore(webkit)
store.prefetch_harness()
store.prefetch_cases(partial + projection)
deps = rust.parent / "deps"
probe = out.resolve() / "suite"
sp.run(["rustc", "--edition", "2024", "-C", "opt-level=3", "--extern",
        f"jsc_rs={deps}/libjsc_rs.rlib", "-L", f"dependency={deps}",
        here / "suite.rs", "-o", probe], check=True)
with (out / "linked.tsv").open("w") as f:
    print("path\tmode\tbytes\tblocks\tsites\tbranches\tranges\tresult", file=f)
    for r in rows:
        if r["path"] in syntax:
            continue
        source = store.read(r["path"])
        code, missing = assemble(store, source, parse_metadata(source), r["mode"])
        assert not missing
        proc = sp.run([probe], input=code, capture_output=True, timeout=30)
        text = proc.stdout.decode().strip()
        print(r["path"], r["mode"], text, sep="\t", file=f)
        assert not proc.returncode and not proc.stderr, (r, proc.stderr)
        assert text.endswith("\tpass" if r["status"] == "pass"
                             else "\tthrow [object Object]"), (r, text)
probe.unlink()
