# SPDX-License-Identifier: BSD-3-Clause
"""Supplement the unchanged upstream replay with paired diagnostics.

Keep the per-calendar comparisons separate from the original aggregate.
No changes to the assertion bodies, harness, engine limits, or expected values.
"""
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

root = Path(__file__).parent
rust, out = sys.argv[1:]
out = Path(out)
out.mkdir(parents=True, exist_ok=True)
native = os.environ["NATIVE_JSC_BIN"]
store = runner.BlobStore(os.environ["WEBKIT_SOURCE"])
store.prefetch_harness()
aggregate = "test/intl402/DateTimeFormat/prototype/formatToParts/compare-to-temporal.js"
shared = ["test/built-ins/Temporal/PlainMonthDay/from/iso-year-used-only-for-overflow.js"]
for kind in ("PlainDate", "PlainDateTime", "PlainYearMonth", "PlainMonthDay", "ZonedDateTime"):
    for suffix in ("monthCode/chinese-calendar-dates", "daysInYear/basic-chinese"):
        if kind != "PlainMonthDay" or suffix.startswith("monthCode"):
            shared.append(f"test/intl402/Temporal/{kind}/prototype/{suffix}.js")
store.prefetch_cases(shared + [aggregate])


def compare(suite, mode, source, **env):
    records = {}
    for name, exe in (("native", native), ("rust", rust)):
        begin = time.perf_counter_ns()
        run = subprocess.run([exe, str(source)], capture_output=True, text=True, timeout=30,
                             env={**os.environ, "TZ": "UTC", **env})
        records[name] = dict(exit=run.returncode, stdout=run.stdout, stderr=run.stderr,
                             wall_ns=time.perf_counter_ns() - begin)
    ok = all(r["exit"] == 0 and not r["stderr"] for r in records.values())
    ok = ok and records["native"]["stdout"] == records["rust"]["stdout"]
    print(json.dumps(dict(suite=suite, mode=mode, **records, matched=ok)), file=log, flush=True)
    return ok


with tempfile.TemporaryDirectory(dir=os.environ["CARGO_TARGET_DIR"]) as tmp, \
        (out / "controls.jsonl").open("w") as log:
    fixture = Path(tmp) / "clock.so"
    subprocess.run(["cc", "-shared", "-fPIC", root / "clock.c", "-o", fixture], check=True)
    passed = []
    for moment in ("1710054000", "1730613600", "-1"):
        passed.append(compare("clock", moment, root / "clock.js", TZ="America/New_York",
                              FIXED_UNIX_SECONDS=moment, LD_PRELOAD=str(fixture)))
    for name in ("years", "months", "locale", "zones", "cross"):
        passed.append(compare(name, "script", root / (name + ".js")))
    path = Path(tmp) / "case.js"
    for relative in shared:
        body = store.read(relative)
        meta = runner.parse_metadata(body)
        for mode in runner.modes_for(meta):
            # Expose the assertion instead of the shell's opaque object diagnostic.
            wrapped = b"try {\n" + body + b"\n} catch (e) { print(String(e)) }"
            script, missing = runner.assemble(store, wrapped, meta, mode)
            assert missing is None
            path.write_bytes(script)
            passed.append(compare(relative, mode, path))
    body = store.read(aggregate)
    meta = runner.parse_metadata(body)
    items = re.search(rb"const nonLunisolarCalendars = \[(.*?)\];", body, re.S).group(1)
    ids = re.findall(rb'"([a-z-]+)"', items)
    assert len(set(ids)) == len(ids) == 12
    for mode in runner.modes_for(meta):
        for calendar in ids:
            case = body.replace(items, b'"' + calendar + b'"', 1)
            script, missing = runner.assemble(store, case, meta, mode)
            assert missing is None
            path.write_bytes(script)
            passed.append(compare(calendar.decode(), mode, path))
print(sum(passed), "matched of", len(passed))
if not all(passed):
    sys.exit(1)
