#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""List reviewed slices present at HEAD and tasks whose inputs are integrated."""
import csv
import pathlib
import re
import subprocess

HERE = pathlib.Path(__file__).resolve().parent


def schedule(rows, integrated):
    items = {row["id"]: row for row in rows}
    if len(items) != len(rows) or "" in items:
        raise ValueError("missing or duplicate task id")
    done = {}
    active = set()
    result = []

    def visit(key):
        if key in done:
            return done[key]
        if key not in items or key in active:
            raise ValueError(f"missing or cyclic dependency at {key}")
        active.add(key)
        task = items[key]
        missing = [x for x in task["needs"].split() if not visit(x)]
        active.remove(key)
        revision = task["verified"]
        if revision != "-" and not re.fullmatch(r"[a-f0-9]{8,40}", revision):
            raise ValueError(f"bad revision for {key}")
        if missing:
            state = "blocked by " + " ".join(missing)
        elif revision == "-":
            state = "ready"
        elif integrated(revision):
            state = "integrated"
        else:
            state = "awaiting " + revision
        done[key] = state == "integrated"
        result.append((task["owner"], key, state, task["deliverable"]))
        return done[key]

    for key in items:
        visit(key)
    return result


def integrated(revision):
    return subprocess.run(
        ["git", "merge-base", "--is-ancestor", revision, "HEAD"], cwd=HERE,
        stderr=subprocess.DEVNULL, check=False
    ).returncode == 0


if __name__ == "__main__":
    with (HERE / "work.tsv").open(encoding="utf-8", newline="") as data:
        for row in schedule(list(csv.DictReader(data, delimiter="\t")), integrated):
            print(*row, sep="\t")
