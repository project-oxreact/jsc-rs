# SPDX-License-Identifier: BSD-3-Clause
"""Compare pinned shell, Rust shell and independently rehydrated compiler output."""
import argparse
import csv
import gzip
import json
import os
from pathlib import Path
import re
import subprocess as sp
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "trace"))
from corpus import blob, scripts

target = Path(os.environ["CARGO_TARGET_DIR"])
native = os.environ["NATIVE_JSC_BIN"]
cli = argparse.ArgumentParser(description=__doc__)
cli.add_argument("out", type=Path)
cli.add_argument("--dev", action="store_true")
opts = cli.parse_args()
out = opts.out
out.mkdir(exist_ok=True, parents=True)
profile = target / ("debug" if opts.dev else "release")
rust = profile / "jsc"


def fixtures():
    yield from scripts()
    for path in [*sorted(HERE.glob("*.js")), HERE.parent / "rounding.js"]:
        yield path.stem, path.read_text()
    yield "loop", """function run(f,x,n){let v=x.a;
for(var i=0;i<n;i++)v=f(x,v);return v}
print(run((x,v)=>x.a+v,{a:14},2));"""
    yield "catch", """function f(flag){let x=37;
try {try { if(flag) throw [5]; return 1; } catch([v]) { throw v+x; }}
catch(e){gc();return e}}
print(f(0),f(1));"""
    yield "eval", "function f(){let x=42;return ()=>eval('x')} print(f()())"
    yield "long-jump", ("function f(x){if(x){" + "x+=1;" * 80 +
                        "}return x}print(f(0),f(1))")


def run(name, engine, args, timing, pairs):
    start = time.perf_counter_ns()
    p = sp.run(args, capture_output=True, text=True, timeout=60)
    timing.write(f"{name}\t{engine}\t{time.perf_counter_ns()-start}\n")
    # Reader diagnostics are raw TSV in links.tsv.
    if engine != "reader" or p.returncode:
        print(json.dumps(dict(name=name, engine=engine, status=p.returncode,
                              stdout=p.stdout, stderr=p.stderr)), file=pairs, flush=True)
    if p.returncode or (p.stderr and engine != "reader"):
        raise RuntimeError((name, engine, p.returncode, p.stdout[-200:], p.stderr[-500:]))
    return p


def cpp_streams(tmp, tool, expected):
    # Freshly emitted bytes and live-variable sets from the same native process.
    cache = tmp / "native"
    cache.mkdir()
    script = cache / "functions.js"
    script.write_bytes((HERE / script.name).read_bytes())
    p = sp.run([native, "--useConcurrentJIT=false", "--dumpBytecodeLivenessResults=true",
                "--diskCachePath=.", script.name], cwd=cache, capture_output=True,
               check=True, text=True)
    (out / "native-live.txt").write_text(p.stderr)
    (out / "native-live.out").write_text(p.stdout)
    assert p.stdout == expected
    image, = cache.glob("*.bytecode-cache")
    for name in ("loop", "choose"):
        body = p.stderr.split(f"Dumping bytecode liveness for {name}#")[1].split("Exit block:")[0]
        size = int(re.search(r", (\d+)\]:", body).group(1))
        parsed = sp.check_output([tool, "--native", name, image, str(size)], text=True)
        (out / f"{name}.native.tsv").write_text(parsed)
        header, *rows = parsed.splitlines()
        assert len(bytes.fromhex(header.split("\t")[1])) == size
        sites = re.findall(r"Live variables:([^\n]*)\n\[ *(\d+)\] (\w+)([^\n]*)", body)
        assert len(sites) == len(rows) > 0
        ends = [s[1] for s in sites[1:]] + [str(size)]
        for (live, pc, op, operands), end, row in zip(sites, ends, rows, strict=True):
            jump = re.search(r"targetLabel:-?\d+\(->(\d+)\)", operands)
            branch = jump.group(1) if jump else "-"
            fall = "-" if op in ("ret", "jmp") else end
            assert row.split("\t") == [pc, end, "op_" + op, branch, fall,
                                       str([int(n) for n in live.split()])], (name, pc, row)


def verify(tmp, timing, pairs, stats):
    tool = tmp / "map"
    deps = profile / "deps"
    sp.run(["rustc", "--edition", "2024", "-C", "opt-level=3", "--extern",
            f"jsc_rs={deps}/libjsc_rs.rlib", "-L", f"dependency={deps}",
            HERE / "map.rs", "-o", tool], check=True)
    timing.write("case\tprocess\twall_ns\n")
    fields = ("case blocks cache_bytes stream_bytes sites explicit_spans live_ranges mapped_spans "
              "exceptional branches backedges out_of_line positions reachable root_maps "
              "eval_fallback frame_limit detach_ns relink_ns analysis_ns").split()
    stats.write("\t".join(fields) + "\n")
    script = tmp / "main.js"
    raw = tmp / "sites.tsv"
    seen = set()
    for name, source in fixtures():
        assert name not in seen
        seen.add(name)
        script.write_text(source)
        ref = run(name, "native", [native, script], timing, pairs)
        shell = run(name, "rust", [rust, script], timing, pairs)
        cmd = [tool, script, name, tmp / "cache.bin"]
        writer = run(name, "writer", cmd, timing, pairs)
        assert not writer.stdout
        reader = run(name, "reader", [*cmd, raw], timing, pairs)
        print(json.dumps(dict(name=name, engine="reader", status=reader.returncode,
                              stdout=reader.stdout)), file=pairs, flush=True)
        assert ref.stdout == shell.stdout == reader.stdout, name
        stats.write(reader.stderr)
        stats.flush()
        row = dict(zip(fields, reader.stderr.strip().split("\t"), strict=True))
        assert row["case"] == name and int(row["sites"]) > 0
        assert int(row["reachable"]) == sum(int(row[k]) for k in
                                              ("root_maps", "eval_fallback", "frame_limit"))
        assert bool(int(row["frame_limit"])) == (name == "wide")
        if name == "functions":
            cpp_streams(tmp, tool, ref.stdout)
        if name == "eval":
            assert int(row["eval_fallback"]) > 0
        if name == "long-jump":
            assert int(row["out_of_line"]) > 0
        if name == "rounding":
            assert len(ref.stdout.splitlines()) == 1152
        if name == "errors":
            errors = ref.stdout.splitlines()
            assert len(errors) == 10 and all("Error 3 21 " in line for line in errors)
            call = "x.with(y,{overflow:'reject'})"
            start = source.index(call)
            with raw.open() as f:
                entries = [s for s in csv.DictReader(f, delimiter="\t")
                           if s["opcode"] == "op_call"
                           and s["span"] == f"Some({start}..{start + len(call)})"]
            assert entries and all(s["line_column"] == "3:21" and s["handler"] != "None"
                                   for s in entries)
        if name == "source":
            with raw.open() as f:
                sites = list(csv.DictReader(f, delimiter="\t"))
            site, = [s for s in sites if s["opcode"] == "op_get_by_val"
                     and s["span"] == "Some(50..59)"]
            assert site["line_column"] == "4:18" and ref.stdout.startswith("TypeError 4 18 ")
        (out / f"{name}.tsv.gz").write_bytes(gzip.compress(raw.read_bytes(), mtime=0))

    lib = tmp / "lib.js"
    lib.write_text("export function read(x){\r\n '😀';\u2029return x.missing}")
    script.write_text("import {read} from './lib.js';try{read(null)}"
                      "catch(e){print(e.name,e.line,e.column,e.message)}")
    ref = run("module", "native", [native, "-m", script], timing, pairs)
    shell = run("module", "rust", [rust, "--module-source", f"lib.js={lib}", "-m", script],
                timing, pairs)
    assert ref.stdout == shell.stdout and ref.stdout.startswith("TypeError 3 9 "), ref.stdout

    # Expose the exact failing assertion before either shell renders a thrown
    # Test262Error. The unmodified test runs separately via runner.py.
    harness = "".join(blob(f"harness/{n}.js") + "\n" for n in ["sta", "assert", "temporalHelpers"])
    case = blob("test/built-ins/Temporal/PlainMonthDay/from/iso-year-used-only-for-overflow.js")
    for mode, prefix in [("sloppy", ""), ("strict", '"use strict";\n')]:
        script.write_text(prefix + harness + "try {\n" + case +
                          "\n} catch(error) {print(error.toString())}")
        ref = run("overflow-" + mode, "native", [native, script], timing, pairs)
        shell = run("overflow-" + mode, "rust", [rust, script], timing, pairs)
        assert ref.stdout == shell.stdout and "1000000000000004" in ref.stdout, ref.stdout
    print(f"{len(seen)} script, cache and tier comparisons, module and both overflow diagnostics matched")


with (tempfile.TemporaryDirectory(dir=target) as directory,
      (out / "elapsed.tsv").open("w") as elapsed,
      (out / "paired.jsonl").open("w") as outputs,
      (out / "links.tsv").open("w") as links):
    verify(Path(directory), elapsed, outputs, links)
