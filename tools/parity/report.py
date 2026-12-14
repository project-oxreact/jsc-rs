#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Build the parity coverage and regression report from recorded results.

Every row is classified. A gate pair is green or red; a Test262 row is
temporal, intl, wasm or language; a C client matched or did not. An
unclassified row makes the report fail instead of disappearing.

Exit status: 0 report written with no red gate pair and no unclassified row,
1 a red pair or unclassified row, 2 unusable input.
"""

from __future__ import annotations

import argparse
import csv
import json
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
REPORT_VERSION = "1.0"


def fail(message: str, code: int = 2) -> "NoReturn":
    print(f"report: {message}", file=sys.stderr)
    raise SystemExit(code)


def classify_test262(path: str) -> str:
    lowered = path.lower()
    if "temporal" in lowered:
        return "temporal"
    if "intl402" in lowered or "/intl" in lowered:
        return "intl"
    if "wasm" in lowered:
        return "wasm"
    if path.startswith("test/language/") or path.startswith("test/built-ins/"):
        return "language"
    if lowered.startswith("test/annexb/"):
        return "annexb"
    return "unclassified"


def read_json(path: pathlib.Path) -> dict:
    if not path.is_file():
        return {}
    return json.loads(path.read_text(encoding="utf-8"))


def read_jsonl(path: pathlib.Path) -> list[dict]:
    if not path.is_file():
        return []
    return [
        json.loads(line)
        for line in path.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results", default=str(HERE / "results"))
    parser.add_argument("--evidence", default=str(HERE / "evidence"))
    parser.add_argument("--out", default=str(HERE / "results/coverage.md"))
    parser.add_argument("--json", default=str(HERE / "results/coverage.json"))
    options = parser.parse_args()

    results = pathlib.Path(options.results)
    evidence = pathlib.Path(options.evidence)
    summary = read_json(results / "summary.json")
    pairs = read_jsonl(results / "pairs.jsonl")
    clients = read_json(results / "clients" / "summary.json") or read_json(
        evidence / "clients" / "summary.json"
    )
    tiers = read_json(results / "tier-entries.json")
    test262_path = results / "test262-open.tsv"

    if not summary and not pairs:
        fail(f"no gate summary or pairs under {results}")

    red = [pair for pair in pairs if not pair.get("ok")]
    by_mode: dict[str, dict[str, int]] = {}
    for pair in pairs:
        mode = pair.get("mode", "interpreter")
        bucket = by_mode.setdefault(mode, {"green": 0, "red": 0})
        bucket["green" if pair.get("ok") else "red"] += 1

    test262_rows = []
    if test262_path.is_file():
        with open(test262_path, encoding="utf-8", newline="") as handle:
            test262_rows = list(csv.DictReader(handle, delimiter="\t"))
    families: dict[str, dict[str, int]] = {}
    unclassified = []
    gained = 0
    lost = 0
    for row in test262_rows:
        family = classify_test262(row.get("path", ""))
        bucket = families.setdefault(family, {"rows": 0, "gained": 0, "lost": 0})
        bucket["rows"] += 1
        if family == "unclassified":
            unclassified.append(row.get("path", ""))
        prior = int(row.get("prior", 0) or 0)
        current = int(row.get("rust", 0) or 0)
        if prior != 0 and current == 0:
            gained += 1
            bucket["gained"] += 1
        if prior == 0 and current != 0:
            lost += 1
            bucket["lost"] += 1

    client_count = clients.get("clients")
    if client_count is None:
        client_count = "unrecorded"

    lines = [
        "# Parity coverage and regression report",
        "",
        f"Report version: `{REPORT_VERSION}`",
        "",
        "This is not a completion percentage. A green pair means the reference",
        "and candidate produced identical exit status, stdout and stderr for that",
        "exact input in the recorded environment.",
        "",
        "## Behaviour gate",
        "",
        f"- Cases: {summary.get('cases', len({pair['case'] for pair in pairs}))}",
        f"- Pairs: {summary.get('total', len(pairs))}",
        f"- Green: {summary.get('green', len(pairs) - len(red))}",
        f"- Red: {len(red)}",
        f"- Modes: {', '.join(summary.get('modes', sorted(by_mode)))}",
        "",
        "| mode | green | red |",
        "| --- | ---: | ---: |",
    ]
    for mode in sorted(by_mode):
        lines.append(f"| {mode} | {by_mode[mode]['green']} | {by_mode[mode]['red']} |")
    if red:
        lines += ["", "Red pairs:", ""]
        for pair in red:
            lines.append(f"- `{pair['case']}` [{pair.get('mode', 'interpreter')}]")

    lines += [
        "",
        "## C clients",
        "",
        f"- Paired clients matched: {client_count}",
    ]

    tier_modes: dict[str, dict[str, int]] = {}
    tier_ok = True
    for record in tiers.get("records", []):
        mode = record.get("mode", "unknown")
        if mode == "baseline" or mode == "ftl":
            entries = int(record.get("entries") or 0)
        elif mode == "dfg":
            entries = int(record.get("graph_entries") or 0)
        elif mode == "auto":
            entries = int(record.get("baseline_entries") or 0) + int(
                record.get("ftl_entries") or 0
            )
        else:
            entries = 0
        bucket = tier_modes.setdefault(mode, {"cases": 0, "with_entries": 0, "entries": 0})
        bucket["cases"] += 1
        bucket["entries"] += entries
        if entries > 0:
            bucket["with_entries"] += 1
        if not record.get("stdout_matches") or not record.get("stats_parsed"):
            tier_ok = False
    if tier_modes:
        lines += [
            "",
            "## Tier entries",
            "",
            "| mode | cases | cases with entries | total entries |",
            "| --- | ---: | ---: | ---: |",
        ]
        for mode in sorted(tier_modes):
            bucket = tier_modes[mode]
            lines.append(
                f"| {mode} | {bucket['cases']} | {bucket['with_entries']} | "
                f"{bucket['entries']} |"
            )
    else:
        lines += ["", "## Tier entries", "", "- unrecorded"]

    lines += [
        "",
        "## Test262 open rows",
        "",
        f"- Open rows: {len(test262_rows)}",
        f"- Gained since the prior run: {gained}",
        f"- Lost since the prior run: {lost}",
        f"- Unclassified: {len(unclassified)}",
        "",
        "| family | rows | gained | lost |",
        "| --- | ---: | ---: | ---: |",
    ]
    for family in sorted(families):
        bucket = families[family]
        lines.append(
            f"| {family} | {bucket['rows']} | {bucket['gained']} | {bucket['lost']} |"
        )
    if unclassified:
        lines += ["", "Unclassified rows:", ""]
        for path in unclassified:
            lines.append(f"- `{path}`")

    lines += [
        "",
        "## Provenance",
        "",
        "| artifact | sha256 |",
        "| --- | --- |",
    ]
    for role, record in (summary.get("binaries") or {}).items():
        if isinstance(record, dict) and record.get("sha256"):
            lines.append(f"| {role} | `{record['sha256']}` |")
    lines += [
        "",
        f"- Source revision: `{summary.get('repository_revision', 'unrecorded')}`",
        f"- Source dirty: {summary.get('repository_dirty', 'unrecorded')}",
    ]
    data = summary.get("data") or {}
    if data:
        lines += [
            f"- ICU: {data.get('icu', 'unrecorded')}",
            f"- Unicode: {data.get('unicode', 'unrecorded')}",
            f"- CLDR: {data.get('cldr', 'unrecorded')}",
            f"- tz: {data.get('tz', 'unrecorded')}",
            f"- tzdata sha256: `{data.get('tzdata_sha256', 'unrecorded')}`",
        ]

    text = "\n".join(lines) + "\n"
    pathlib.Path(options.out).write_text(text, encoding="utf-8")
    record = {
        "kind": "coverage",
        "report_version": REPORT_VERSION,
        "gate": summary,
        "pairs": len(pairs),
        "red": len(red),
        "modes": by_mode,
        "clients": client_count,
        "tier_entries": {
            "recorded": bool(tier_modes),
            "modes": tier_modes,
            "ok": tier_ok,
        },
        "test262": {
            "open": len(test262_rows),
            "gained": gained,
            "lost": lost,
            "families": families,
            "unclassified": unclassified,
        },
        "ok": not red and not unclassified and lost == 0 and tier_ok,
    }
    pathlib.Path(options.json).write_text(
        json.dumps(record, indent=2) + "\n", encoding="utf-8"
    )
    print(
        f"report: pairs={len(pairs)} red={len(red)} clients={client_count} "
        f"test262_open={len(test262_rows)} lost={lost} "
        f"unclassified={len(unclassified)}",
        file=sys.stderr,
    )
    if red or unclassified or lost:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
