# SPDX-License-Identifier: BSD-3-Clause
"""Check pinned parse negatives on both CLI paths and both syntax-check APIs."""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("rust")
parser.add_argument("probe", help="compiled round_trip.rs")
args = parser.parse_args()
native = os.environ["NATIVE_JSC_BIN"]
pin = "6468bf53e0a3a1fb364fc0bd894b35dbc50af01b"


def units(s):
    return len(s.encode("utf-16-le")) // 2


def check(path, goal, token, script):
    raw = sp.check_output(["git", "-C", os.environ["WEBKIT_SOURCE"], "show",
                           f"{pin}:JSTests/test262/test/language/statements/{path}"])
    module = goal == "module"
    assert b"phase: parse" in raw and b"type: SyntaxError" in raw and b"$DONOTEVALUATE();" in raw
    assert (b"flags: [module]" if module else b"flags: [onlyStrict]") in raw
    source = ("" if module else '"use strict";\n') + raw.decode()
    script.write_bytes(source.encode())
    before = source[:source.rindex(token)]
    line = before.count("\n") + 1
    column = 1 + units(before.rsplit("\n", 1)[-1])
    start, end = units(before), units(before + token)
    expected = f"{line}\t{column}\t{start}\t{end}\t{token}\n"
    span = sp.check_output([args.probe, script, path, goal], text=True)
    assert span == expected, (path, expected, span)

    syntax = "checkModuleSyntax" if module else "checkScriptSyntax"
    code = f"try{{{syntax}({json.dumps(source)})}}catch(e){{print(e)}}"
    diagnostic = sp.check_output([native, "-e", code], text=True)
    assert diagnostic.startswith("SyntaxError: ") and diagnostic.endswith(f":{line}\n")
    assert sp.check_output([args.rust, "-e", code], text=True) == diagnostic, path
    message = diagnostic.removeprefix("SyntaxError: ").removesuffix(f":{line}\n")
    for engine in (native, args.rust):
        run = sp.run([engine, *(["-m"] if module else []), script], text=True, capture_output=True)
        report = run.stdout + run.stderr
        assert run.returncode > 0 and message in report, (path, report)
        if engine == native:
            assert f"Exception: SyntaxError: {message}" in report and f":{line}\n" in report, report
        elif module:
            assert "Module error: cannot parse" in report and f"at {line}:{column})" in report, report
        else:
            assert f"SyntaxError at {line}:{column}: {message}" in report, report
    print(f"{path}\t{goal}\tparse\t{line}:{column}\t{start}..{end}\t{token}\t{message}")


with tempfile.TemporaryDirectory(dir=os.environ["CARGO_TARGET_DIR"]) as tmp:
    script = Path(tmp) / "case.js"
    for suffix, spelling in [("", "await"), ("-escaped", r"aw\u0061it")]:
        check(f"labeled/value-await-module{suffix}.js", "module", spelling, script)
    for suffix, spelling in [("", "yield"), ("-escaped", r"yi\u0065ld")]:
        check(f"labeled/value-yield-strict{suffix}.js", "strict", spelling, script)
    for name in ("arguments", "eval"):
        check(f"try/catch-parameter-boundnames-restriction-{name}-negative-early.js",
              "strict", name, script)
