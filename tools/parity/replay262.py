#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Replay the finish map's frozen Test262 selection from the pinned WebKit Git tree."""
import argparse
import concurrent.futures
import csv
import hashlib
import os
import subprocess
import sys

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


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("screen", help="map evidence/test262-screen.tsv")
    cli.add_argument("rust")
    cli.add_argument("native")
    cli.add_argument("--workers", type=int, default=3)
    args = cli.parse_args()
    with open(args.screen, "rb") as handle:
        digest = hashlib.file_digest(handle, "sha256").hexdigest()
    if digest != "3b78264e5378103d3d89ed2e49da3fc4ab606c42843eddf4eb3f56909381e97d":
        raise SystemExit("Expected the original test262-screen.tsv from the finish map")
    with open(args.screen, encoding="utf-8") as handle:
        rows = list(csv.DictReader(handle, delimiter="\t"))
    if len(rows) != 2048 or len(set(r["path"] for r in rows)) != 2048:
        raise SystemExit("Expected 2048 distinct cases")
    paths = ["harness/sta.js", "harness/assert.js"] + [r["path"] for r in rows]
    sta, assertions, *scripts = sources(os.environ["WEBKIT_SOURCE"], paths)
    harness = sta + b"\n" + assertions + b"\n"
    os.environ.update(TZ="UTC", LANG="C.UTF-8")

    def run(exe, code):
        try:
            # The native shell does not accept '-' for standard input.
            proc = subprocess.run([exe, "-e", code] if exe == args.native else [exe, "-"],
                                  input=None if exe == args.native else code,
                                  capture_output=True, timeout=4)
            msg = (proc.stderr or proc.stdout).decode(errors="replace")
            return proc.returncode, " ".join(msg.split())[:240]
        except subprocess.TimeoutExpired:
            return 124, "timeout"

    for exe in (args.rust, args.native):
        if run(exe, harness + b"assert.sameValue(1,1);")[0] or not run(exe, harness + b"assert.sameValue(1,2);")[0]:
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
