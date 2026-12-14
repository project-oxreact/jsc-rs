#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Opt-in retained Application benchmark against the pinned JSC C API."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import random
import statistics
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
PIN = HERE.parents[1] / "webkit-pin.json"
VARIANTS = ("primitive", "callback")


def count(value):
    n = int(value)
    # Even the largest weighted sum over a signed 32-bit count is exact in f64.
    if not 0 < n <= 2**31 - 1:
        raise argparse.ArgumentTypeError("expected a positive 32-bit count")
    return n


def workload(variant, arity, calls):
    names = ",".join("abc"[:arity])
    expr = "1" + "".join(("+a", "+10*b", "+100*c")[:arity])
    if variant == "callback":
        expr = f"host({names})"
    source = f"(function retained({names}){{return {expr}}})"
    # Independent oracle over full eight-call cycles and the final partial cycle.
    cycle = [1 + sum((x + 10 * j) * 10**j for j in range(arity)) for x in range(1, 9)]
    repeats, tail = divmod(calls, 8)
    return dict(variant=variant, arity=arity, source=source,
                checksum=repeats * sum(cycle) + sum(cycle[:tail]),
                callbacks=calls if variant == "callback" else 0)


def validate(stdout, case, warmups, rounds):
    rows = stdout.splitlines()
    if len(rows) != warmups + rounds:
        raise ValueError(f"expected {warmups + rounds} batches, got {len(rows)}")
    samples = []
    for index, row in enumerate(rows):
        batch, elapsed, checksum, callbacks = map(int, row.split("\t"))
        if (batch, checksum, callbacks) != (index, case["checksum"], case["callbacks"]):
            raise ValueError(f"unexpected batch, checksum or callback count at {index}: {row}")
        if index < warmups:
            if elapsed != 0:
                raise ValueError("warmup was timed")
        elif elapsed <= 0:
            raise ValueError("missing batch time")
        else:
            samples.append(elapsed)
    return samples


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def build(directory, rlib, webkit, profile):
    native = webkit / "lib/libJavaScriptCore.so.1"
    pin = json.loads(PIN.read_text())
    if digest(native) != pin["native_library_sha256"]:
        raise ValueError(f"native library differs from {PIN.name}")
    level = "0" if profile == "debug" else "3"
    subprocess.run(["rustc", "--edition=2024", "-C", f"opt-level={level}",
                    HERE / "app.rs", "--extern", f"jsc_rs={rlib}", "-o", directory / "rust"],
                   check=True)
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", f"-O{level}",
                    "-I", webkit / "JavaScriptCore/Headers", HERE / "native.c", native,
                    "-o", directory / "native"], check=True)
    return dict(webkit=pin["webkit_revision"], native_library=pin["native_library_sha256"],
                rust_library=digest(rlib), native=digest(directory / "native"),
                rust=digest(directory / "rust"),
                sources={f: digest(HERE / f) for f in ("bench.py", "app.rs", "native.c")})


def run_host(executable, case, options, env, pair, order, log):
    args = [case["source"], case["arity"], options.calls, options.warmups,
            options.rounds, case["checksum"], case["callbacks"]]
    record = dict(host=executable.name, variant=case["variant"], arity=case["arity"],
                  pair=pair, order=order)
    try:
        proc = subprocess.run([executable, *map(str, args)], capture_output=True, env=env,
                              timeout=options.timeout)
        record.update(exit=proc.returncode, stdout=proc.stdout.decode(errors="replace"),
                      stderr=proc.stderr.decode(errors="replace"))
        if proc.returncode or proc.stderr:
            raise ValueError(f"exit {proc.returncode}, stderr {record['stderr']!r}")
        record["timed_ns"] = validate(record["stdout"], case, options.warmups, options.rounds)
    except subprocess.TimeoutExpired as exc:
        record.update(error="timeout", stdout=(exc.stdout or b"").decode(errors="replace"),
                      stderr=(exc.stderr or b"").decode(errors="replace"))
    except (ValueError, OSError) as exc:
        record["error"] = str(exc)
    print(json.dumps(record), file=log, flush=True)
    return record


def benchmark(options, directory, webkit, artifacts):
    if options.cpu is not None:
        os.sched_setaffinity(0, {options.cpu})
    env = {k: v for k, v in os.environ.items() if not k.startswith(("JSC_", "JSCRS_"))}
    env.pop("LD_PRELOAD", None)
    env.update(TZ="UTC", LANG="C.UTF-8", LC_ALL="C.UTF-8")
    hosts = {"rust": env, "native": dict(env, LD_LIBRARY_PATH=str(webkit / "lib"))}
    cases = [workload(variant, n, options.calls)
             for variant in VARIANTS if options.variant in ("both", variant)
             for n in range(4) if options.arity in (None, n)]
    settings = {key: val for key, val in vars(options).items() if key != "out"}
    manifest = dict(options=settings, artifacts=artifacts, cases=cases,
                    cpu_affinity=sorted(os.sched_getaffinity(0)), python=sys.version,
                    rustc=subprocess.check_output(["rustc", "-V"], text=True).strip(),
                    cc=subprocess.check_output(["cc", "--version"], text=True).splitlines()[0])
    out = Path(options.out)
    out.mkdir(parents=True, exist_ok=False)
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    rng = random.Random(options.seed)
    summary = ["profile\tvariant\tarity\tcalls\tchecksum\tcallbacks\trust_ns_per_call\tnative_ns_per_call"]
    with (out / "runs.jsonl").open("w") as log:
        for case in cases:
            times = {name: [] for name in hosts}
            for pair in range(options.pairs):
                order = list(hosts)
                rng.shuffle(order)
                results = [run_host(directory / host, case, options, hosts[host], pair, i, log)
                           for i, host in enumerate(order)]
                for result in results:
                    host = result["host"]
                    if "error" in result:
                        raise ValueError(f"{host} {case['variant']}/{case['arity']} pair {pair}: "
                                         f"{result['error']} (see {out / 'runs.jsonl'})")
                    times[host].append(statistics.median(result["timed_ns"]) / options.calls)
            fields = [options.profile, case["variant"], case["arity"], options.calls,
                      case["checksum"], case["callbacks"], statistics.median(times["rust"]),
                      statistics.median(times["native"])]
            summary.append("\t".join(map(str, fields)))
            print(f"{case['variant']}/{case['arity']} verified checksum={case['checksum']} "
                  f"callbacks={case['callbacks']} per batch on both hosts")
    (out / "summary.tsv").write_text("\n".join(summary) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, help="new directory for manifest, raw runs and summary")
    parser.add_argument("--profile", choices=("debug", "release"), default="debug",
                        help="select an existing CARGO_TARGET_DIR profile (default: debug)")
    parser.add_argument("--variant", choices=("both", *VARIANTS), default="both")
    parser.add_argument("--arity", type=int, choices=range(4))
    parser.add_argument("--calls", type=count, default=128, help="calls per batch")
    parser.add_argument("--warmups", type=count, default=3, help="untimed batches")
    parser.add_argument("--rounds", type=count, default=5, help="timed batches")
    parser.add_argument("--pairs", type=count, default=1, help="fresh process pairs per case")
    parser.add_argument("--seed", type=int, default=438, help="host order seed")
    parser.add_argument("--cpu", type=int, help="pin both hosts to one logical CPU")
    parser.add_argument("--timeout", type=count, default=60, help="seconds per host process")
    options = parser.parse_args()
    if not os.getenv("WEBKIT_RELEASE") or not os.getenv("CARGO_TARGET_DIR"):
        parser.error("set WEBKIT_RELEASE and CARGO_TARGET_DIR")
    target = Path(os.environ["CARGO_TARGET_DIR"]).resolve()
    webkit = Path(os.environ["WEBKIT_RELEASE"]).resolve()
    rlib = target / options.profile / "libjsc_rs.rlib"
    if not rlib.is_file():
        parser.error(f"missing prebuilt {rlib}")
    if options.cpu is not None and options.cpu not in os.sched_getaffinity(0):
        parser.error("choose a CPU in the current affinity mask")
    if Path(options.out).exists():
        parser.error("use a new output directory")
    try:
        with tempfile.TemporaryDirectory(dir=target, prefix="retained-") as temp:
            directory = Path(temp)
            artifacts = build(directory, rlib, webkit, options.profile)
            benchmark(options, directory, webkit, artifacts)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        sys.exit(f"retained: {exc}")


if __name__ == "__main__":
    main()
