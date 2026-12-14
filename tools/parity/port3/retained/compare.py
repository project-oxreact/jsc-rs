#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Linux release comparison of retained Application and C calls against the pin."""

import argparse
import json
import os
from pathlib import Path
import random
from statistics import median
import subprocess
import tempfile
import time

import bench

# Exact sources and batch sizes from the kit's probes/warm.py. The oracle
# also works at other batch sizes for the allocation slope measurements.
KIT = {
    "add": ("(function add(x){return x+1})", lambda x: x + 1),
    "arithmetic": ("(function f(x){let s=0;for(let i=0;i<500;i++)s=(s+x+i)|0;return s})",
                   lambda x: 500 * x + 499 * 250),
    "field": ("(function f(x){let o={a:x};for(let i=0;i<80;i++)o.a+=i;return o.a})",
              lambda x: x + 79 * 40),
    "array": ("(function f(x){let a=[x,2,3,4],s=0;for(let i=0;i<128;i++)s+=a[i&3];return s})",
              lambda x: (x + 9) * 32),
}


def case_for(name, calls):
    if name in KIT:
        source, answer = KIT[name]
        return dict(arity=1, source=source, callbacks=0,
                    checksum=sum(answer(i % 8 + 1) for i in range(calls)))
    variant, arity = name.split("/")
    return bench.workload(variant, int(arity), calls)


def capture(args, env):
    # wait4 gives CPU, peak RSS and context switches for this child only.
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        start = time.monotonic()
        with subprocess.Popen(args, env=env, stdout=out, stderr=err) as child:
            while True:
                pid, status, usage = os.wait4(child.pid, os.WNOHANG)
                if pid:
                    child.returncode = os.waitstatus_to_exitcode(status)
                    break
                if time.monotonic() - start > 60:
                    child.kill()
                time.sleep(.001)
        out.seek(0)
        err.seek(0)
        return dict(exit=child.returncode, stdout=out.read().decode(errors="replace"),
                    stderr=err.read().decode(errors="replace"),
                    user_s=usage.ru_utime, system_s=usage.ru_stime, rss_kib=usage.ru_maxrss,
                    voluntary=usage.ru_nvcsw, involuntary=usage.ru_nivcsw)


def counters(text):
    result = {}
    for line in text.splitlines():
        tag, *fields = line.split()
        if tag not in ("jsc-rs", "driver", "allocation") or not fields:
            raise ValueError(f"unexpected profiler output {line!r}")
        for field in fields:
            key, value = field.split("=")
            if key in result or not value.isdecimal():
                raise ValueError(f"invalid counter {field}")
            result[key] = int(value)
    return result


def verify(host, case, mode, calls, batches, data):
    if mode == "timed":
        if data:
            raise ValueError("unexpected stderr in timed run")
        return
    if mode == "alloc":
        if set(data) != {"requests", "bytes"} or not min(data.values()):
            raise ValueError("invalid allocation report")
        return
    total = calls * batches
    effects = case["callbacks"] * batches
    required = ["setup_ns", "evaluate_ns", "consume_ns"]
    if host == "bridge":
        required.extend(["queue_ns", "import_ns", "direct_lookup_ns", "direct_convert_ns",
                         "export_ns", "execution_ns"])
    if host == "app":
        required.extend(["convert_ns", "root_ns", "execution_ns"])
    if any(not data.get(key) for key in required):
        raise ValueError(f"missing profile stage on {host}")
    expected = {}
    if host in ("app", "bridge"):
        expected.update(calls=total, arguments=total * case["arity"], begins=1, throws=0)
    if host == "bridge":
        expected.update(direct=total, fallback=0, yields=effects, resumes=effects,
                        failures=0, root_hits=total * 2,
                        primitive_imports=total * case["arity"] + effects)
    if host == "app":
        expected.update(callbacks=effects, roots=total + 1, reused=total - 1)
    for key, value in expected.items():
        if data.get(key) != value:
            raise ValueError(f"{host} {key} expected {value}, got {data.get(key)}")


def run(log, env, host, binary, name, calls, mode, pair=0, order=0):
    case = case_for(name, calls)
    warm, rounds = (3, 11) if mode == "timed" else (1, 1)
    args = [case["source"], case["arity"], calls, warm, rounds, case["checksum"], case["callbacks"]]
    record = capture([binary, *map(str, args)], env)
    record.update(mode=mode, case=name, calls=calls, host=host, pair=pair, order=order)
    try:
        if record["exit"]:
            raise ValueError(f"{name} {host} exited {record['exit']}")
        samples = bench.validate(record["stdout"], case, warm, rounds)
        data = counters(record["stderr"])
        verify(host, case, mode, calls, warm + rounds, data)
        if mode == "timed":
            return median(samples) / calls
        return data
    finally:
        print(json.dumps(record), file=log, flush=True)


def drivers(directory, release, before, webkit):
    artifacts = bench.build(directory, release / "libjsc_rs.rlib", webkit, "release")
    cc = ["cc", "-O3", "-std=c11", "-Wall", "-Wextra", "-Werror"]
    subprocess.run([*cc, "-I", webkit / "JavaScriptCore/Headers", bench.HERE / "native.c",
                    "-L", release, "-ljsc_rs", "-o", directory / "bridge"], check=True)
    subprocess.run([*cc, "-shared", "-fPIC", bench.HERE / "alloc.c",
                    "-o", directory / "alloc.so"], check=True)
    hosts = {"native": ("native", webkit / "lib"), "app": ("rust", None),
             "bridge": ("bridge", release)}
    if before:
        subprocess.run(["rustc", "--edition=2024", "-O", bench.HERE / "app.rs", "--extern",
                        f"jsc_rs={before / 'libjsc_rs.rlib'}", "-o", directory / "old"], check=True)
        hosts.update(old_app=("old", None), old_bridge=("bridge", before))
        artifacts["old_rlib"] = bench.digest(before / "libjsc_rs.rlib")
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("JSC_", "JSCRS_", "LD_PRELOAD", "LD_LIBRARY_PATH"))}
    env.update(TZ="UTC", LANG="C.UTF-8", LC_ALL="C.UTF-8")
    commands = {}
    for host, (program, lib) in hosts.items():
        binary = directory / program
        local = env.copy()
        if lib:
            local.update(LD_LIBRARY_PATH=str(lib))
            so = "libJavaScriptCore.so.1" if host == "native" else "libjsc_rs.so"
            linked = subprocess.check_output(["ldd", binary], env=local, text=True)
            if f"=> {lib / so} " not in linked:
                raise ValueError(f"{host} did not load the selected library")
            artifacts[host + "_so"] = bench.digest(lib / so)
        commands[host] = (local, binary)
        artifacts[host + "_exe"] = bench.digest(binary)
    artifacts["sources"].update({f: bench.digest(bench.HERE / f) for f in ("compare.py", "alloc.c")})
    return artifacts, commands


def compare(options, directory, release, webkit):
    artifacts, hosts = drivers(directory, release, options.before, webkit)
    names = [f"{v}/{i}" for v in bench.VARIANTS for i in range(4)] + list(KIT)
    cases = {name: 8 if name in KIT and name != "add" else 500 for name in names}
    manifest = dict(artifacts=artifacts, pairs=options.pairs, cpu=options.cpu, seed=438,
                    rustc=subprocess.check_output(["rustc", "-V"], text=True).strip(),
                    cc=subprocess.check_output(["cc", "--version"], text=True).splitlines()[0],
                    warmups=3, rounds=11, timezone="UTC", locale="C.UTF-8",
                    cases={k: dict(calls=v, **case_for(k, v)) for k, v in cases.items()})
    out = options.out
    out.mkdir(parents=True, exist_ok=False)
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    rng = random.Random(438)
    summary = ["case\thost\tmedian_ns\tpaired_native_ratio\trequests_per_call\tbytes_per_call"]
    with (out / "raw.jsonl").open("x") as log:
        for name, calls in cases.items():
            times = {host: [] for host in hosts}
            for pair in range(options.pairs):
                order = list(hosts)
                rng.shuffle(order)
                for i, host in enumerate(order):
                    env, binary = hosts[host]
                    times[host].append(run(log, env, host, binary, name, calls, "timed", pair, i))
            for host, (env, binary) in hosts.items():
                profile = dict(env, JSCRS_BENCH_SETUP="1", JSCRS_HOST_STATS="1")
                run(log, profile, host, binary, name, calls, "profile")
                allocation = dict(env, LD_PRELOAD=str(directory / "alloc.so"))
                small, large = [run(log, allocation, host, binary, name, n, "alloc")
                                for n in (calls, 3 * calls)]
                # Two batches in each allocation process, including warmup.
                slopes = [(large[k] - small[k]) / (4 * calls) for k in ("requests", "bytes")]
                ratio = median(x / y for x, y in zip(times[host], times["native"]))
                summary.append("\t".join(map(str, [name, host, median(times[host]), ratio, *slopes])))
            print(f"{name} validated on {len(hosts)} hosts", flush=True)
    (out / "summary.tsv").write_text("\n".join(summary) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--before", type=Path, help="saved release library directory")
    parser.add_argument("--cpu", required=True, type=int)
    parser.add_argument("--pairs", type=bench.count, default=7)
    options = parser.parse_args()
    if options.before:
        options.before = options.before.resolve()
    if options.cpu not in os.sched_getaffinity(0):
        parser.error("choose an allowed CPU")
    os.sched_setaffinity(0, {options.cpu})
    release = Path(os.environ["CARGO_TARGET_DIR"]).resolve() / "release"
    webkit = Path(os.environ["WEBKIT_RELEASE"]).resolve()
    with tempfile.TemporaryDirectory(dir=release.parent) as temp:
        compare(options, Path(temp), release, webkit)


if __name__ == "__main__":
    main()
