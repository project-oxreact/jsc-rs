#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Replay frozen and holdout diagnostic scripts from the pinned WebKit Git tree."""
import argparse
import concurrent.futures
import csv
import hashlib
import os
import subprocess
import sys
import tempfile

PIN = "6468bf53e0a3a1fb364fc0bd894b35dbc50af01b"


def sources(checkout, paths):
    git = ["git", "-C", checkout]
    tree = subprocess.check_output(git + ["ls-tree", "-r", PIN, "JSTests/test262/"])
    ids = {}
    for entry in tree.decode().splitlines():
        info, path = entry.split("\t", 1)
        ids[path.removeprefix("JSTests/test262/")] = info.split()[2]
    request = "".join(ids[path] + "\n" for path in paths)
    blobs = subprocess.check_output(git + ["--no-lazy-fetch", "cat-file", "--batch"],
                                    input=request.encode())
    pos = 0
    for path in paths:
        end = blobs.index(b"\n", pos)
        fields = blobs[pos:end].decode().split()
        if fields[:2] != [ids[path], "blob"]:
            raise SystemExit(f"Missing pinned blob for {path}. Fetch the Test262 tree first.")
        pos = end + 1 + int(fields[2])
        yield blobs[end+1:pos]
        pos += 1


def checked_rows(path, expected):
    with open(path, "rb") as handle:
        data = handle.read()
    if hashlib.sha256(data).hexdigest() != expected:
        raise SystemExit(f"Unexpected parity kit input: {path}")
    return list(csv.DictReader(data.decode().splitlines(keepends=True), delimiter="\t"))


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("screen", help="map evidence/test262-screen.tsv")
    cli.add_argument("rust")
    cli.add_argument("native")
    cli.add_argument("--workers", type=int, default=3)
    cli.add_argument("--holdout", help="parity kit evidence/holdout.tsv, replayed after the frozen cases")
    cli.add_argument("--checkpoint", help="parity kit evidence/current262.tsv for the merged Rust baseline")
    args = cli.parse_args()
    if os.path.samefile(args.rust, args.native):
        cli.error("Expected distinct native and Rust executables")
    if args.workers < 1:
        cli.error("Expected at least one worker")
    rows = checked_rows(args.screen, "3b78264e5378103d3d89ed2e49da3fc4ab606c42843eddf4eb3f56909381e97d")
    if len(rows) != 2048 or len(set(r["path"] for r in rows)) != 2048:
        raise SystemExit("Expected 2048 distinct cases")
    if args.checkpoint:
        checkpoint = checked_rows(args.checkpoint, "a3cac6c82cc34720627c419aa78c0f6adce783bd5d0122e46402c961a6763ab7")
        for row, prior in zip(rows, checkpoint, strict=True):
            if (row["path"], row["mode"]) != (prior["path"], prior["mode"]):
                raise SystemExit("Unexpected checkpoint path or mode")
            # The kit's native column came from GTK. Use only its Rust results.
            row["exit"] = prior["rust"]
    if args.holdout:
        more = checked_rows(args.holdout, "27bd5778464ae330372cff05e5418f89e9cdf813b569f66b8eb7318bb8c427f1")
        rows.extend(more)
        if len(rows) != 4008 or len({r["path"] for r in rows}) != 4008:
            raise SystemExit("Expected 1960 distinct additional scripts")
    paths = ["harness/sta.js", "harness/assert.js"] + [r["path"] for r in rows]
    sta, assertions, *scripts = sources(os.environ["WEBKIT_SOURCE"], paths)
    harness = sta + b"\n" + assertions + b"\n"
    os.environ.update(TZ="UTC", LANG="C.UTF-8")

    def run(exe, code):
        try:
            # A few source files contain literal NUL bytes. argv cannot
            # carry those, and native JSC does not read stdin through '-'.
            if exe == args.native and b"\0" in code:
                with tempfile.NamedTemporaryFile(suffix=".js") as source:
                    source.write(code)
                    source.flush()
                    proc = subprocess.run([exe, source.name], capture_output=True, timeout=4)
            else:
                proc = subprocess.run([exe, "-e", code] if exe == args.native else [exe, "-"],
                                      input=None if exe == args.native else code,
                                      capture_output=True, timeout=4)
            msg = (proc.stderr or proc.stdout).decode(errors="replace")
            return proc.returncode, " ".join(msg.split())[:240]
        except subprocess.TimeoutExpired:
            return 124, "timeout"

    for exe in (args.rust, args.native):
        if run(exe, harness + b"assert.sameValue(1,1);")[0] or run(exe, harness + b"assert.sameValue(1,2);")[0] not in (1, 3):
            raise SystemExit(f"Harness self-check failed for {exe}")

    def compare(pair):
        row, script = pair
        prefix = b'"use strict";\n' if row["mode"] == "onlyStrict" else b""
        code = prefix + harness + script + b"\n"
        ref, ref_msg = run(args.native, code)
        got, message = run(args.rust, code)
        return row["path"], row["mode"], row["exit"], ref, got, ref_msg, message

    out = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    out.writerow(["path", "mode", "prior", "native", "rust", "native_message", "rust_message"])
    with concurrent.futures.ThreadPoolExecutor(args.workers) as pool:
        out.writerows(pool.map(compare, zip(rows, scripts)))


if __name__ == "__main__":
    main()
