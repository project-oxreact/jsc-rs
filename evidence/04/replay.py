# SPDX-License-Identifier: BSD-3-Clause
"""Paired replay of all six routed language and 128 partial-date cases."""
import argparse
import csv
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

pin = "6468bf53e0a3a1fb364fc0bd894b35dbc50af01b"
root = Path(os.environ["KIT"])
native = os.environ["NATIVE_JSC"]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("rust")
parser.add_argument("--language-only", action="store_true")
parser.add_argument("--round-trip", type=Path, help="compiled round_trip.rs probe for language scripts")
args = parser.parse_args()
rust = args.rust
with (root / "backlog.tsv").open() as f:
    rows = [r for r in csv.DictReader(f, delimiter="\t") if r["agent"] == "04" or (
        r["agent"] == "07" and any(f"/Temporal/{t}/" in r["path"]
                                   for t in ["PlainMonthDay", "PlainYearMonth"]))]
assert len(rows) == 134 and len(set(r["path"] for r in rows)) == 134
if args.language_only:
    rows = [r for r in rows if r["agent"] == "04"]
    assert len(rows) == 6


def run(exe, script):
    try:
        p = sp.run([exe, script], capture_output=True, timeout=15)
        return [p.returncode, p.stdout.decode(errors="replace"), p.stderr.decode(errors="replace")]
    except sp.TimeoutExpired as e:
        return ["timeout", (e.stdout or b"").decode(errors="replace"),
                (e.stderr or b"").decode(errors="replace")]


def dependency(path, rust_result):
    if "new Temporal.Duration(" in str(rust_result):
        return "07", "Duration constructor and slot coercion"
    if "lone-options-accepted.js" in path:
        return "lead/06", "Date.prototype.toLocaleString compilation and ISO month data"
    if "/intl402/" in path:
        if "calendarresolvefields" in path:
            return "07/04", "non-ISO field validation order"
        if "/toLocaleString/" in path:
            return "06/07/04", "calendar conversion and DateTimeFormat projection"
        if "month-code" in path or "leap-month" in path:
            return "07/04", "calendar-specific month code and leap month resolution"
        return "07/04", "non-ISO calendar identity and field conversion"
    return "04", "investigate paired difference"


writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
writer.writerow("set path mode native_exit native_stdout native_stderr rust_exit rust_stdout rust_stderr owner dependency".split())
with tempfile.TemporaryDirectory(dir=os.environ["CARGO_TARGET_DIR"]) as tmp, sp.Popen(
    ["git", "-C", os.environ["WEBKIT_SOURCE"], "cat-file", "--batch"],
    stdin=sp.PIPE, stdout=sp.PIPE
) as git:
    def source(path):
        git.stdin.write(f"{pin}:JSTests/test262/{path}\n".encode())
        git.stdin.flush()
        header = git.stdout.readline().split()
        assert len(header) == 3 and header[1] == b"blob", (path, header)
        blob = git.stdout.read(int(header[-1]))
        assert git.stdout.read(1) == b"\n"
        return blob

    harness = source("harness/sta.js") + b"\n" + source("harness/assert.js") + b"\n"
    script = Path(tmp) / "case.js"
    for row in rows:
        path = row["path"]
        test = source(path)
        assert row["mode"] == "default" and not any(
            flag in test.replace(b"\nflags: [noStrict]\n", b"\n") for flag in (b"\nflags:", b"\nnegative:", b"\nincludes:")), path
        script.write_bytes(harness + test)
        ref, actual = run(native, script), run(rust, script)
        gap = ("-", "-") if ref == actual == [0, "", ""] else dependency(path, actual)
        streams = [str(v).replace("\n", "\\n") for v in [*ref, *actual]]
        writer.writerow([row["set"], path, row["mode"], *streams, *gap])
        if args.round_trip and row["agent"] == "04":
            sp.run([args.round_trip, script, Path(path).name], check=True, stdout=sys.stderr)
        if args.language_only and gap != ("-", "-"):
            raise SystemExit(f"paired language failure: {path}")
    git.stdin.close()
    assert git.wait() == 0
