#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Join a full replay to the pinned parity kit without hiding losses or timeouts."""
import argparse
import collections
import csv
import json
import sys
from pathlib import Path

from replay262 import checked_rows


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("kit", type=Path)
    cli.add_argument("replay", type=Path)
    args = cli.parse_args()
    evidence = args.kit / "evidence"
    frozen = checked_rows(evidence / "current262.tsv",
                          "a3cac6c82cc34720627c419aa78c0f6adce783bd5d0122e46402c961a6763ab7")
    extra = checked_rows(evidence / "holdout.tsv",
                         "27bd5778464ae330372cff05e5418f89e9cdf813b569f66b8eb7318bb8c427f1")
    cases = checked_rows(args.kit / "backlog.tsv",
                         "2c91d194d72cfa009f8fdd50076ad1d3224331527b25217d73ed8683903250bb")
    owners = {r["path"]: r for r in cases}
    with args.replay.open(newline="") as f:
        values = list(csv.DictReader(f, delimiter="\t"))
    if len(values) != len(frozen) + len(extra):
        cli.error("incomplete diagnostic replay")
    report = []
    counts = collections.defaultdict(collections.Counter)
    for i, (before, after) in enumerate(zip(frozen + extra, values, strict=True)):
        name = "frozen" if i < len(frozen) else "holdout"
        prior = before["rust" if name == "frozen" else "exit"]
        path = before["path"]
        if (path, before["mode"], prior) != (after["path"], after["mode"], after["prior"]):
            cli.error(f"unexpected row at {path}")
        if (path in owners) != (prior != "0"):
            cli.error(f"backlog disagrees with baseline at {path}")
        row = owners.get(path, {})
        now = int(after["rust"])
        if int(after["native"]):
            state = "reference-error"
        elif prior == "0":
            state = "lost" if now else "unchanged"
        elif not now:
            state = "new-pass"
        elif now == 124:
            state = "timeout"
        elif "BudgetExceeded" in after["rust_message"]:
            state = "budget"
        else:
            state = "open"
        counts[name][state] += 1
        if state != "unchanged":
            report.append([name, row.get("agent", ""), row.get("family", ""), state, path,
                           after["mode"], prior, after["native"], now, after["rust_message"]])
    out = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    out.writerow("set agent family status path mode prior native rust message".split())
    out.writerows(report)
    print(json.dumps(counts, sort_keys=True), file=sys.stderr)
    if any(v["lost"] or v["reference-error"] for v in counts.values()):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
