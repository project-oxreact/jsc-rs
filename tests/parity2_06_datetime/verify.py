# SPDX-License-Identifier: BSD-3-Clause
"""Regenerate pinned Intl tables and compare DateTimeFormat with JSCOnly.

Run under Linux/glibc with NATIVE_JSC_BIN, WEBKIT_SOURCE and CARGO_TARGET_DIR.
Use --system or --portable with a compiled jsc shell, or neither for data only.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
SERVICES = ROOT / "src/intl/services"
DATES = ROOT / "src/intl_date_time_format"
NATIVE = os.environ["NATIVE_JSC_BIN"]
ENV = dict(os.environ, TZ="UTC", LC_ALL="C.UTF-8", NATIVE_JSC=NATIVE, PYTHONDONTWRITEBYTECODE="1")
PINS = json.loads((SERVICES / "versions.json").read_text())


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def library_hashes(binary):
    js = 'print(new Intl.DateTimeFormat("fr-FR",{timeZone:"America/New_York"}).format(0))'
    result = subprocess.run([binary, "-e", js], check=True, capture_output=True,
                            env=dict(ENV, LD_DEBUG="libs"), text=True)
    paths = re.findall(r"calling init: (.*?/libicu(?:uc|i18n|data)\.so[^\s]*)", result.stderr)
    return {Path(path).resolve().name: digest(Path(path)) for path in paths}


def snapshot():
    head = subprocess.check_output(["git", "-C", ENV["WEBKIT_SOURCE"], "rev-parse", "HEAD"],
                                   text=True).strip()
    check(head == PINS["webkit"], f"unexpected WebKit revision {head}")
    check((ROOT / PINS["license"]).is_file(), "missing Unicode data license")
    hashes = {}
    with tempfile.TemporaryDirectory(dir=ENV["CARGO_TARGET_DIR"]) as work:
        for source, programs in [(SERVICES, ["generate.py", "zone_rules.py"]),
                                 (DATES, ["generate.py"])]:
            dest = Path(work) / source.name
            dest.mkdir()
            for script in source.glob("*.js"):
                shutil.copy(script, dest)
            for program in programs:
                subprocess.run([sys.executable, source / program], cwd=dest, env=ENV, check=True)
            for table in sorted(dest.glob("*.tsv")):
                original = source / table.name
                check(table.read_bytes() == original.read_bytes(), f"regeneration mismatch {original}")
                hashes[str(original.relative_to(ROOT))] = digest(table)
    check(hashes == PINS["sha256"], "generated data manifest does not match")
    print(f'{len(hashes)} identical tables, WebKit {head}, ICU {PINS["icu"]}, '
          f'Unicode {PINS["unicode"]}, CLDR {PINS["cldr"]}, tzdb {PINS["tzdb"]}')


def compare(binary, label, rows, body):
    count = 0
    for start in range(0, len(rows), 40):
        batch = rows[start:start+40]
        script = "for (const row of " + json.dumps(batch) + ") {" + body + "}"
        def run(shell):
            result = subprocess.run([shell, "-e", script], env=ENV, capture_output=True, check=True)
            check(not result.stderr, result.stderr[:200])
            output = result.stdout.splitlines()
            check(len(output) == len(batch), f"{label} incomplete output")
            return output
        for row, oracle, actual in zip(batch, run(NATIVE), run(binary)):
            check(oracle == actual, f"{label} {row}: {oracle!r} != {actual!r}")
            count += 1
    print(f"{label} {count}/{len(rows)} exact")


def probe(binary, system):
    check(library_hashes(binary) == (PINS["libraries"] if system else {}),
          "unexpected ICU libraries loaded by Rust")
    systems = [line.split("\t")[0] for line in (DATES / "numbers.tsv").read_text().splitlines()]
    requests = []
    for tag in ("en-US", "de-DE", "fr-FR", "ar-EG", "ar", "en-GB"):
        for nu in systems:
            for options in [dict(timeZone="UTC"),
                            dict(timeZone="+05:30", year="numeric", month="2-digit", day="2-digit",
                                 hour="2-digit", minute="2-digit", second="2-digit", fractionalSecondDigits=3)]:
                requests.append([tag+"-u-nu-"+nu, options])
        for nu in ["arab", "hanidec", "latn", "mathbold", "roman"]:
            for matcher in ["lookup", "best fit"]:
                requests.append([["zz-ZZ",tag+"-u-ca-gregory-nu-arab"],
                                 dict(localeMatcher=matcher, numberingSystem=nu,
                                      dateStyle="full", timeStyle="short", timeZone="UTC")])
    compare(binary, "numbering and locale fallback", requests, """
        const f=new Intl.DateTimeFormat(row[0],row[1]), t=1582999312789;
        print(JSON.stringify([f.resolvedOptions(),f.format(t),f.formatToParts(t),f.format(t)]));
    """)
    zones = [line.split("\t")[0] for line in (SERVICES / "zones.tsv").read_text().splitlines()]
    compare(binary, "zone identifiers and six historical/modern/future offsets", zones, """
        const f=new Intl.DateTimeFormat("en-GB",{timeZone:row,year:"numeric",month:"2-digit",
            day:"2-digit",hour:"2-digit",minute:"2-digit",second:"2-digit",timeZoneName:"longOffset"});
        const dates=[-2208988800000,0,1609459200000,1625097600000,4102444800000,16725225600000];
        print(JSON.stringify([row,f.resolvedOptions().timeZone,...dates.map(t=>f.format(t))]));
    """)
    if system:
        compare(binary, "consumer zone transitions", zones, """
            const result = [];
            for (const ns of [0n, 1609459200000000000n]) {
                const z = new Temporal.ZonedDateTime(ns, row);
                const prev = z.getTimeZoneTransition("previous"), next = z.getTimeZoneTransition("next");
                result.push([z.timeZoneId, z.offset, prev?.epochMilliseconds, next?.epochMilliseconds]);
            }
            print(JSON.stringify(result));
        """)
        values = dict(line.split("\t") for line in (SERVICES / "values.tsv").read_text().splitlines())
        calendars = values["calendar"].split(",") + ["islamic", "islamicc", "ethiopic-amete-alem", "notreal"]
        compare(binary, "calendar options and aliases", calendars, """
            const f = new Intl.DateTimeFormat("en-US", {calendar:row, timeZone:"UTC"});
            print(JSON.stringify([f.resolvedOptions(),f.format(1582999312789),f.formatToParts(1582999312789)]));
        """)
        tags = [line.split("\t")[0] for line in (SERVICES / "locales.tsv").read_text().splitlines()]
        requests = [tag + extension for tag in tags for extension in (
            "", "-u-ca-aaaa-nu-zzzz", "-u-ca-iso8601-nu-arab", "-u-ca-islamic", "-u-nu-hanidec"
        )]
        compare(binary, "ICU date locales and extensions", requests, """
            const f=new Intl.DateTimeFormat(["zz",row],{timeZone:"UTC"});
            print(JSON.stringify([row,f.resolvedOptions(),f.format(1582999312789),f.formatToParts(1582999312789)]));
        """)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--portable", type=Path)
    parser.add_argument("--system", type=Path)
    args = parser.parse_args()
    check(library_hashes(NATIVE) == PINS["libraries"], "pinned JSC loaded unexpected ICU libraries")
    snapshot()
    if args.portable:
        probe(args.portable, False)
    if args.system:
        probe(args.system, True)
