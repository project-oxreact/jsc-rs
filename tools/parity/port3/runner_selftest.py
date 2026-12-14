#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Focused tests for the offline Test262 runner metadata and classification.

These tests do not need a WebKit checkout, a Rust build or either engine. They
exercise the parsing rules that decide strict/sloppy modes, includes, negative
phases and unsupported features, plus the pass/fail classification on
synthetic process results.

Run: python3 tools/parity/port3/runner_selftest.py
"""

from __future__ import annotations

import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import runner  # noqa: E402


def source(frontmatter: str) -> bytes:
    return f"/*---\n{frontmatter}\n---*/\nvar x = 1;\n".encode()


def check(condition: bool, message: str) -> None:
    if not condition:
        print(f"runner_selftest: FAIL: {message}", file=sys.stderr)
        raise SystemExit(1)


def test_metadata() -> None:
    meta = runner.parse_metadata(
        source(
            "description: test\n"
            "includes: [propertyHelper.js, sta.js]\n"
            "flags: [onlyStrict, async]\n"
            "features: [Symbol, Proxy]\n"
            "negative:\n"
            "  phase: runtime\n"
            "  type: TypeError\n"
        )
    )
    check(meta["includes"] == ["propertyHelper.js", "sta.js"], "inline includes")
    check(meta["flags"] == ["onlyStrict", "async"], "inline flags")
    check(meta["features"] == ["Symbol", "Proxy"], "inline features")
    check(meta["negative"] == {"phase": "runtime", "type": "TypeError"}, "negative fields")
    check(meta["async"] and not meta["module"] and not meta["raw"], "flag booleans")

    multiline = runner.parse_metadata(
        source(
            "info: |\n"
            "  ignored block scalar\n"
            "  still ignored\n"
            "includes:\n"
            "  - assert.js\n"
            "  - doneprintHandle.js\n"
            "flags:\n"
            "  - noStrict\n"
            "features:\n"
            "  - let\n"
        )
    )
    check(multiline["includes"] == ["assert.js", "doneprintHandle.js"], "multiline includes")
    check(multiline["flags"] == ["noStrict"], "multiline flags")
    check(multiline["features"] == ["let"], "multiline features")

    missing = runner.parse_metadata(b"var x = 1;\n")
    check(missing["flags"] == [] and missing["negative"] is None, "absent frontmatter")


def test_modes() -> None:
    base = runner.parse_metadata(source("description: x"))
    check(runner.modes_for(base) == ["sloppy", "strict"], "default both modes")
    only = runner.parse_metadata(source("flags: [onlyStrict]"))
    check(runner.modes_for(only) == ["strict"], "onlyStrict")
    no = runner.parse_metadata(source("flags: [noStrict]"))
    check(runner.modes_for(no) == ["sloppy"], "noStrict")
    raw = runner.parse_metadata(source("flags: [raw]"))
    check(runner.modes_for(raw) == ["raw"], "raw")
    module = runner.parse_metadata(source("flags: [module]"))
    check(runner.modes_for(module) == ["module"], "module")


def test_unsupported() -> None:
    temporal = runner.parse_metadata(source("features: [Temporal]"))
    check(runner.unsupported_reason(temporal, False) == "feature Temporal", "Temporal unsupported")
    check(runner.unsupported_reason(temporal, True) is None, "force unsupported feature")
    module = runner.parse_metadata(source("flags: [module]"))
    check("module" in (runner.unsupported_reason(module, True) or ""), "module unsupported")


def result(exit_code: int, stdout: str = "", stderr: str = "") -> dict:
    return {"exit": exit_code, "stdout": stdout, "stderr": stderr, "timeout": False}


def test_classification() -> None:
    positive = runner.parse_metadata(source("description: x"))
    passed = runner.classify(positive, "sloppy", result(0), result(0))
    check(passed["status"] == "pass", "positive pass")
    rust_fail = runner.classify(positive, "sloppy", result(0), result(1, stderr="Exception: TypeError: x"))
    check(rust_fail["status"] == "rust-fail", "positive rust failure")
    unsupported = runner.classify(
        positive, "sloppy", result(0), result(1, stderr="Unsupported call target at UTF-16 offset 0")
    )
    check(unsupported["status"] == "rust-unsupported", "rust unsupported")

    negative = runner.parse_metadata(
        source("negative:\n  phase: parse\n  type: SyntaxError\n")
    )
    native = result(3, stdout="Exception: SyntaxError: Unexpected token")
    rust = result(1, stderr="SyntaxError at 2:1: expected ';'")
    both = runner.classify(negative, "sloppy", native, rust)
    check(both["status"] == "pass", "negative parse both engines")
    check(both["native_class"] == "SyntaxError" and both["rust_class"] == "SyntaxError", "classes")
    check(both["native_phase"] == "parse" and both["rust_phase"] == "parse", "phases")

    late = result(3, stdout=runner.STARTED+"\nException: SyntaxError: thrown at runtime")
    check(not runner.negative_ok(negative, late), "runtime error cannot satisfy a parse rejection")
    runtime_syntax = runner.parse_metadata(source("negative:\n  phase: runtime\n  type: SyntaxError\n"))
    check(runner.negative_ok(runtime_syntax, late), "runtime SyntaxError")
    check(not runner.negative_ok(runtime_syntax, native), "parser error cannot satisfy runtime expectation")
    wrong = runner.classify(negative, "sloppy", native, result(0))
    check(wrong["status"] == "rust-fail", "negative not thrown")

    runtime = runner.parse_metadata(
        source("negative:\n  phase: runtime\n  type: TypeError\n")
    )
    mismatch = runner.classify(
        runtime,
        "sloppy",
        result(3, stdout=runner.STARTED+"\nException: TypeError: x"),
        result(3, stdout="Exception: ReferenceError: x"),
    )
    check(mismatch["status"] == "rust-fail", "wrong negative class")
    check(mismatch["rust_class"] == "ReferenceError", "wrong class recorded")


def test_async_markers() -> None:
    positive = runner.parse_metadata(source("flags: [async]"))
    ok = runner.classify(
        positive, "sloppy", result(0, stdout=runner.ASYNC_OK), result(0, stdout=runner.ASYNC_OK)
    )
    check(ok["status"] == "pass", "async complete")
    fail = runner.classify(
        positive, "sloppy", result(0, stdout=runner.ASYNC_OK), result(0, stdout=runner.ASYNC_FAIL)
    )
    check(fail["status"] == "rust-fail", "async failure marker")


def main() -> int:
    test_metadata()
    test_modes()
    test_unsupported()
    test_classification()
    test_async_markers()
    print("runner_selftest: all checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
