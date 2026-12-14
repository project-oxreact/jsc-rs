# SPDX-License-Identifier: BSD-3-Clause
"""Run from the root after the release seed build. Keep compiler counters separate from timing."""
import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile
import time

from corpus import HERE, PIN, dual_cases, early_cases, scripts
from instrument import build
from table import WIDTHS, summarize, tsv

target = Path(os.environ["CARGO_TARGET_DIR"])
native = Path(os.environ["NATIVE_JSC_BIN"])
no_cache = [native, "--useSourceProviderCache=false", "--useCodeCache=false"]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--profile", choices=["debug", "release"], default="release")
parser.add_argument("--out", type=Path, required=True)
args = parser.parse_args()
root = args.out
root.mkdir(parents=True, exist_ok=True)
plain = target / args.profile / "jsc"
if not __debug__:
    raise RuntimeError("the verifier requires Python assertions")
probe = build()
deps = plain.parent / "deps"


def helper(source):
    binary = probe / source.stem
    sp.run(["rustc", "--edition", "2024", "--extern", f"jsc_rs={deps}/libjsc_rs.rlib",
            "-L", f"dependency={deps}", source, "-o", binary], check=True)
    return binary


reader = helper(HERE / "parse.rs")


def run(argv, **extra):
    env = dict(os.environ)
    env.pop("TRACE_RAW", None)
    env.pop("TRACE_WIDTH", None)
    env.pop("TRACE_SYMBOL", None)
    env.update(extra)
    start = time.perf_counter_ns()
    p = sp.run(argv, env=env, capture_output=True, text=True, timeout=30)
    return p, time.perf_counter_ns() - start


def record(name, mode, engine, p, ns):
    def clean(data):
        return data.replace(str(script), "<case.js>").replace(str(script.parent / "lib.js"), "<lib.js>")
    pairs.write(json.dumps(dict(case=name, goal=mode, engine=engine, exit=p.returncode,
                                stdout=clean(p.stdout), stderr=clean(p.stderr)), sort_keys=True) + "\n")
    if args.profile == "release" and engine in ("native", "rust"):
        timing.writerow([name, mode, engine, ns])


def compare(name, mode, text, negative):
    script.write_text(text)
    flags = ["-m"] if mode == "module" else []
    commands = [("native", [native, *flags, script]),
                ("uncached-native", [*no_cache, *flags, script]),
                ("rust", [plain, *flags, script]), ("reparse", [reader, mode, script])]
    results = []
    for kind, argv in commands:
        result, elapsed = run(argv)
        record(name, mode, kind, result, elapsed)
        results.append(result)
    ref, uncached, rust, parsed = results
    assert not parsed.returncode, (name, mode, parsed.stderr)
    if negative:
        assert parsed.stderr.startswith("parse\t"), (name, mode, parsed.stderr)
        assert all("entered" not in p.stdout for p in results)
        assert all(p.returncode > 0 for p in (ref, uncached, rust)), (name, mode)
        assert all("SyntaxError" in p.stderr + p.stdout for p in (ref, uncached))
        assert ("cannot parse" if mode == "module" else "SyntaxError") in rust.stderr + rust.stdout
        syntax = "checkModuleSyntax" if mode == "module" else "checkScriptSyntax"
        code = f"try{{{syntax}({json.dumps(text)})}}catch(e){{print(e)}}"
        lines = []
        for kind, exe in (("syntax-native", native), ("syntax-rust", plain)):
            proc, elapsed = run([exe, "-e", code])
            record(name, mode, kind, proc, elapsed)
            assert proc.returncode == 0 and not proc.stderr
            lines.append(proc.stdout)
        assert lines[0].startswith("SyntaxError: ") and lines[0] == lines[1], (name, mode, lines)
        message, line = lines[0].rstrip().rsplit(":", 1)
        assert ref.stdout == uncached.stdout and ref.stderr == uncached.stderr
        assert message in ref.stdout + ref.stderr and f":{line}\n" in ref.stdout + ref.stderr
        return
    assert all(p.returncode == 0 and not p.stderr for p in (ref, uncached, rust)), (name, mode, results)
    assert ref.stdout == uncached.stdout == rust.stdout == parsed.stdout, (name, mode, results)
    assert parsed.stderr.startswith(mode + "\t")
    if name == "unused" and mode == "script":
        assert "linked=false" in parsed.stderr
    if name in ("nested", "symbol") and mode == "script":
        assert "linked=true" in parsed.stderr
    if name in ("unused", "nested") and mode == "script":
        for kind, cmd in (("parse-native", [native]), ("parse-uncached-native", no_cache)):
            p, elapsed = run([*cmd, "--reportParseTimes=true", "--reportBytecodeCompileTimes=true", script])
            record(name, mode, kind, p, elapsed)
            assert p.returncode == 0 and p.stdout == ref.stdout
            count = 1 if name == "unused" else 3
            assert p.stderr.count("Parsed #") == p.stderr.count("Compiled #") == count
    return ref.stdout


def imports():
    lib = script.parent / "lib.js"
    script.write_text("""import {make} from './lib.js';
print("entry");
try {make()} catch(e) {print(e.name,e.line,e.column,e.message)}
""")
    for name, source, reason in [
        ("parse", "export function make(){class X extends Symbol{constructor(){} constructor(){}}}",
         "Cannot declare multiple constructors in a single class."),
        ("link", "export function missing(){}", "make"),
        ("heritage", "export function make(){return class Bad extends\n   (Symbol.for) {}}", None),
        ("super", "export function make(){class X extends Symbol{constructor(){super(1)}} new X()}", None),
    ]:
        lib.write_text('print("dependency");\n' + source)
        runs = []
        for engine, args in [("native", [native]), ("uncached-native", no_cache),
                             ("rust", [plain, "--module-source", f"lib.js={lib}"])]:
            p, elapsed = run([*args, "-m", script])
            record(f"import-{name}", "module", engine, p, elapsed)
            runs.append(p)
            if reason:
                assert p.returncode > 0 and reason in p.stdout + p.stderr
                assert not {"entry", "dependency"}.intersection(p.stdout.splitlines())
                if engine == "rust":
                    assert ("cannot parse" if name == "parse" else "has no export") in p.stderr
                else:
                    assert "SyntaxError:" in p.stdout
            else:
                assert not p.returncode and not p.stderr
                assert p.stdout.startswith("dependency\nentry\nTypeError ")
                assert p.stdout == runs[0].stdout


def symbol_trace(expected):
    dump, _ = run([native, "--dumpGeneratedBytecodes=true", script])
    assert dump.returncode == 0 and dump.stdout == expected
    lines = [line for line in dump.stderr.splitlines() if re.search(
        r"\] (is_constructor |super_construct(_varargs)? |throw_static_error .*The superclass is not a constructor)", line)]
    for op in ("is_constructor", "throw_static_error", "super_construct", "super_construct_varargs"):
        assert any(f"] {op} " in line for line in lines)
    (root / "native-construct.txt").write_text("\n".join(lines) + "\n")
    traced, _ = run([probe / "debug/jsc", script], TRACE_SYMBOL="1")
    assert traced.returncode == 0 and traced.stdout == expected
    trace = [line for line in traced.stderr.splitlines() if not line[0].isdigit()]
    (root / "rust-construct.txt").write_text("\n".join(trace) + "\n")
    assert trace[:6] == ["heritage accepted\tSymbol"] * 6
    assert "heritage rejected\tSymbol.for" in trace
    assert "not_constructor\tsuper=true\tsuper(...args)" in trace
    assert "not_constructor\tsuper=true\tsuper(arg())" in trace
    assert len([s for s in trace if s.startswith("construct Symbol")]) == 5
    assert "direct Symbol\tconstruct=true\tnew Symbol(arg())" in trace


def counters(name, floor, p):
    assert p.returncode == 0, (name, floor, p.stderr[-1500:])
    assert p.stderr
    for row in csv.reader(p.stderr.splitlines(), delimiter="\t"):
        assert len(row) == 5 and int(row[4]) > 0, (name, row)
        events.writerow([name, floor, *row])


def test262():
    paths = (HERE / "paths.txt").read_text().splitlines()
    raw = probe / "test262.json"
    sp.run(["python3", "-B", "tools/parity/port3/runner.py", "--native", native, "--rust", plain,
            "--webkit", os.environ["WEBKIT_SOURCE"], "--workers", "1", "--json", raw,
            "--out", probe / "test262.tsv",
            "--paths", *paths], check=True)
    data = json.loads(raw.read_text())
    rows = data["rows"]
    assert data["pin"] == PIN and set(paths) == {r["path"] for r in rows}
    with (root / "test262.jsonl").open("w") as f:
        for row in rows:
            f.write(json.dumps(row) + "\n")
    assert len(rows) == 108 and all(r["status"] == "pass" and r["native_ok"] and r["rust_ok"]
                                    and r["native_phase"] == r["rust_phase"] for r in rows)
    with (root / "negative.tsv").open("w") as f:
        sp.run(["python3", "-B", HERE.parent / "negative.py", plain, helper(HERE.parent / "round_trip.rs")],
               check=True, stdout=f)


with (root / "paired.jsonl").open("w") as pairs, (root / "events.tsv").open("w") as f, \
        (root / "elapsed.tsv").open("w") as t, tempfile.TemporaryDirectory(dir=target) as tmp:
    script = Path(tmp) / "case.js"
    events, timing = tsv(f), tsv(t)
    events.writerow("case minimum id width step event count".split())
    timing.writerow("case goal engine nanoseconds".split())
    raw, _ = run([probe / "raw"], TRACE_RAW="1")
    counters("scalar", "-", raw)
    ordinary, _ = run([helper(HERE.parent / "raw_frames.rs")])
    assert ordinary.returncode == 0 and not ordinary.stderr and ordinary.stdout == raw.stdout
    (root / "scalar.tsv").write_text(raw.stdout)
    for name, text in scripts():
        if name == "wide":
            # This source is intentionally larger than the lazy parser's
            # MAX_DYNAMIC_SOURCE. Exercise it via the ordinary shells.
            script.write_text(text)
            host = []
            for kind, exe in (("native", native), ("rust", plain)):
                p, elapsed = run([exe, script])
                record(name, "script", kind, p, elapsed)
                assert not p.returncode and not p.stderr and not p.stdout, (kind, p)
                host.append(p.stdout)
            expected = host[0]
        else:
            expected = compare(name, "script", text, False)
        if name == "symbol":
            symbol_trace(expected)
        for width in WIDTHS:
            measured, _ = run([probe / "debug/jsc", script], TRACE_WIDTH=str(width))
            counters(name, width, measured)
            assert measured.stdout == expected, (name, width, measured.stdout)
        if name in ("symbol", "symbol-valid-as-extends-value", "new-symbol-with-super-throws"):
            compare(name, "module", text, False)
    for name, text in early_cases():
        for goal in ("script", "module"):
            compare(name, goal, "print('entered');\n" + text, True)
    for name, text in dual_cases():
        for goal in ("script", "module"):
            invalid = name == "duplicate-export" or (goal == "script" and name == "module-export") \
                or (goal == "module" and name in ("await", "yield"))
            compare(name, goal, text, invalid)
    imports()
summarize(root)
test262()
for label, file in (("native", native), ("rust", plain), ("schema", Path("src/bytecode/schema.rs"))):
    print(label, hashlib.sha256(file.read_bytes()).hexdigest())
