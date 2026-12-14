# SPDX-License-Identifier: BSD-3-Clause
"""Run one cold constructor per process, then repeat after GC and abrupt reads."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import time

from routed import ENV, HERE, NATIVE, PINS, check, library_hashes

SERVICES = ("Locale DateTimeFormat NumberFormat PluralRules RelativeTimeFormat "
            "Segmenter DisplayNames DurationFormat Collator ListFormat callers").split()
TAGS = ["en-US", "de-DE", "fr-FR", "ar-EG-u-nu-arab", "zz"]


def capture(shell, code, dest, label):
    start = time.perf_counter_ns()
    result = subprocess.run([shell, "-e", code], env=ENV, capture_output=True)
    elapsed = time.perf_counter_ns() - start
    (dest / (label + ".out")).write_bytes(result.stdout)
    (dest / (label + ".err")).write_bytes(result.stderr)
    return result.returncode, result.stdout, result.stderr, elapsed


def verify(output, size):
    status, stdout, stderr, _ = output
    check(status == 0 and not stderr, f"probe failed {status}: {stderr[:200]}")
    rows = [json.loads(line) for line in stdout.splitlines()]
    check(len(rows) == size, "incomplete guest trace")
    phases = Counter(row[2] for row in rows)
    for name in ("cold", "warm", "throw", "change", "restore"):
        check(phases[name] == (7 if size == 35 else 1), f"unexpected {name} count")
    return phases


def main(args):
    shells = dict(native=NATIVE, release=args.system, disabled=args.portable)
    for name, binary in shells.items():
        check(library_hashes(binary) == ({} if name == "disabled" else PINS["libraries"]),
              f"unexpected ICU provider for {name}")
        (args.out / name).mkdir(parents=True, exist_ok=True)
    source = (HERE / "constructors.js").read_text()
    failures = []
    totals = Counter()
    times = {name: [] for name in shells}
    with (args.out / "runs.jsonl").open("w") as stream:
        for service in SERVICES:
            for tag in TAGS:
                label = service + "-" + tag
                call = (f'callerTrace("{tag}");' if service == "callers"
                        else f'constructorTrace("{service}","{tag}");')
                code = (source + "\n" + call).encode()
                reference = None
                for name, binary in shells.items():
                    result = capture(binary, code, args.out / name, label)
                    status, stdout, stderr, elapsed = result
                    if name == "native":
                        reference = result[:3]
                    exact = reference == result[:3]
                    print(json.dumps(dict(case=label, shell=name, exit=status,
                          bytes=len(stdout), stderr_bytes=len(stderr), ns=elapsed,
                          script_sha256=hashlib.sha256(code).hexdigest(),
                          stdout_sha256=hashlib.sha256(stdout).hexdigest(),
                          exact=exact)), file=stream)
                    if name == "disabled":
                        totals["portable_exact" if exact else "portable_difference"] += 1
                        # Missing service constructors are a deliberate feature
                        # boundary. A crash or an unrelated throw is a failure.
                        if service in ("Segmenter", "Collator") and status == 1 and (
                                b"TypeError: undefined is not a constructor" in stderr):
                            continue
                        try:
                            verify(result, 35 if service == "callers" else 7)
                        except ValueError as error:
                            failures.append((name, label, str(error)))
                        continue
                    try:
                        phases = verify(result, 35 if service == "callers" else 7)
                        check(exact, f"byte difference {label}")
                    except ValueError as error:
                        failures.append((name, label, str(error)))
                        continue
                    if name == "release":
                        totals.update(phases)
                        totals["exact_process_pairs"] += 1
                        totals["stdout_bytes"] += len(stdout)
                    times[name].append(elapsed)
    print(dict(totals))
    for name in ("native", "release"):
        if times[name]:
            print(name, "median process wall ns", statistics.median(times[name]))
    check(not failures, f"paired failures: {failures}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--system", required=True)
    parser.add_argument("--portable", required=True)
    parser.add_argument("--out", type=Path, required=True)
    main(parser.parse_args())
