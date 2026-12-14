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
import subprocess
import sys
import tempfile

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
    check(runner.unsupported_reason(temporal) is None, "Temporal is attempted by default")
    check(
        runner.unsupported_reason(temporal, {"Temporal"}) == "excluded feature Temporal",
        "Temporal can be explicitly excluded",
    )
    check(
        runner.exclusion_status("excluded feature Temporal") == "excluded",
        "excluded feature is not a pass",
    )
    for feature in ("Intl.Segmenter", "Intl.DisplayNames"):
        meta = runner.parse_metadata(source(f"features: [{feature}]"))
        check(runner.unsupported_reason(meta) is None, f"{feature} is attempted")
        check(feature not in runner.TRIAGE_EXCLUSIONS, f"{feature} stale skip removed")
    unknown = runner.parse_metadata(source("features: [FutureProposal]"))
    check(runner.unsupported_reason(unknown) is None, "unknown feature is attempted")
    module = runner.parse_metadata(source("flags: [module]"))
    check(runner.unsupported_reason(module) is None, "module mode is attempted")
    raw_parse = runner.parse_metadata(
        source("flags: [raw]\nnegative:\n  phase: parse\n  type: SyntaxError")
    )
    check(runner.unsupported_reason(raw_parse) is None, "raw parse negative is runnable")
    raw_runtime = runner.parse_metadata(
        source("flags: [raw]\nnegative:\n  phase: runtime\n  type: EvalError")
    )
    check(
        "raw negative" in (runner.unsupported_reason(raw_runtime) or ""),
        "raw runtime negative remains unsupported",
    )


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

    resolution = runner.parse_metadata(
        source("flags: [module]\nnegative:\n  phase: resolution\n  type: SyntaxError\n")
    )
    resolution_native = result(
        3, stdout="Exception: SyntaxError: Indirectly exported binding cannot be resolved due to ambiguous bindings"
    )
    resolution_rust = result(
        1, stderr='Module error: ambiguous export "x" in module "main.js"'
    )
    resolution_result = runner.classify(resolution, "module", resolution_native, resolution_rust)
    check(resolution_result["status"] == "pass", "module resolution control passes")
    check(
        resolution_result["native_phase"] == "resolution"
        and resolution_result["rust_phase"] == "resolution",
        "resolution phase is not parse",
    )
    duplicate = runner.parse_metadata(
        source("flags: [module]\nnegative:\n  phase: parse\n  type: SyntaxError\n")
    )
    duplicate_native = result(3, stdout="Exception: SyntaxError: Cannot export a duplicate name 'x'.")
    duplicate_rust = result(1, stderr="Module error: cannot parse main.js (duplicate export 'x')")
    duplicate_result = runner.classify(duplicate, "module", duplicate_native, duplicate_rust)
    check(duplicate_result["status"] == "pass", "module parse control passes")
    check(duplicate_result["rust_phase"] == "parse", "duplicate export remains parse")
    missing_link_native = result(
        3, stdout="Exception: SyntaxError: Cannot find module './missing.js'"
    )
    missing_link_rust = result(1, stderr="Module error: cannot resolve \"missing.js\"")
    check(runner.error_class("Exception: TypeError: circular") == "TypeError", "TypeError kept")
    check(
        runner.error_class("Exception: ReferenceError: unresolved") == "ReferenceError",
        "ReferenceError kept",
    )
    check(
        runner.error_class('Module error: cannot parse "circular.js" (duplicate export)')
        == "SyntaxError",
        "module parse class",
    )
    check(
        runner.error_class('Module error: cannot resolve "ambiguous.js"') == "SyntaxError",
        "module link class",
    )
    check(
        runner.observed_phase(
            duplicate, result(3, stdout="Exception: SyntaxError: circular")
        )
        == "parse",
        "script SyntaxError with circular word is parse",
    )
    check(
        runner.observed_phase(
            duplicate,
            result(1, stderr='Module error: cannot parse "ambiguous.js" (duplicate export)'),
        )
        == "parse",
        "module path word does not change parse phase",
    )
    exponent = runner.observed_phase(
        duplicate,
        result(
            3,
            stdout="Exception: SyntaxError: Unexpected token '**'. Ambiguous unary expression in the left hand side of the exponentiation expression; parentheses must be used to disambiguate the expression.",
        ),
    )
    check(exponent == "parse", "exponentiation SyntaxError stays parse")
    missing_export = runner.parse_metadata(
        source("flags: [module]\nnegative:\n  phase: resolution\n  type: SyntaxError\n")
    )
    missing_export_native = result(
        3, stdout="Exception: SyntaxError: Indirectly exported binding name 'x' is not found."
    )
    missing_export_rust = result(
        1, stderr='Module error: module "main.js" has no export "x"'
    )
    missing_export_result = runner.classify(
        missing_export, "module", missing_export_native, missing_export_rust
    )
    check(missing_export_result["status"] == "pass", "missing export resolution passes")
    check(
        missing_export_result["native_phase"] == "resolution"
        and missing_export_result["rust_phase"] == "resolution",
        "missing export is resolution",
    )
    missing_link = runner.classify(
        duplicate, "module", missing_link_native, missing_link_rust
    )
    check(missing_link["status"] != "pass", "missing dependency cannot satisfy parse")
    check(
        missing_link["native_phase"] == "resolution"
        and missing_link["rust_phase"] == "resolution",
        "missing dependency is resolution, not parse",
    )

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


def make_repo(root: pathlib.Path) -> str:
    repo = root / "webkit"
    repo.mkdir()
    files = {
        "harness/sta.js": "function Test262Error(m){this.message=m;}\n",
        "harness/assert.js": "function assertSame(a,b){if(a!==b)throw new Test262Error('x');}\n",
        "harness/extra.js": "var extra = 1;\n",
        "harness/doneprintHandle.js": "function $DONE(){}\n",
        "test/good.js": (
            "/*---\nincludes: [extra.js]\n---*/\n"
            "assertSame(1, 1);\n"
        ),
        "test/missing-include.js": (
            "/*---\nincludes: [not-there.js]\n---*/\n"
            "assertSame(1, 1);\n"
        ),
        "test/one.js": "/*---\n---*/\nvar one = 1;\n",
        "test/two.js": "/*---\n---*/\nvar two = 2;\n",
        "test/mod/entry.js": '/*---\nflags: [module]\n---*/\nimport { value } from "./dep.js";\nexport const seen = value;\n',
        "test/mod/dep.js": "export const value = 42;\n",
        "test/mod/bare.js": '/*---\nflags: [module]\n---*/\nimport value from "pkg";\n',
        "test/mod/outside.js": '/*---\nflags: [module]\n---*/\nimport value from "../dep.js";\n',
        "test/mod/missing.js": '/*---\nflags: [module]\n---*/\nimport value from "./nope.js";\n',
        "test/dep.js": "export const value = 1;\n",
        "test/mod/self.js": '/*---\nflags: [module]\n---*/\nimport "./self.js";\n',
        "test/mod/implicit-a.js": '/*---\nflags: [module]\n---*/\nimport "./implicit-b";\n',
        "test/mod/implicit-b.js": '/*---\nflags: [module]\n---*/\nimport "./implicit-a";\n',
        "test/mod/commented.js": (
            '/*---\nflags: [module]\n---*/\n'
            '// import x from "./comment-missing.js";\n'
            '/* export { y } from "./block-missing.js"; */\n'
            'const s = "import z from \'./string-missing.js\'";\n'
            'const r = /import q from "./regex-missing.js"/;\n'
        ),
        "test/mod/nested/entry.js": '/*---\nflags: [module]\n---*/\nimport "./fixtures/leaf.js";\n',
        "test/mod/nested/fixtures/leaf.js": "export const leaf = 1;\n",
        "test/mod/outside-suite.js": '/*---\nflags: [module]\n---*/\nimport "../../harness/sta.js";\n',
        "test/mod/dynamic.js": '/*---\nflags: [module]\n---*/\nconst name = "./dep.js"; import(name);\n',
        "test/mod/entry-collision.js": '/*---\nflags: [module]\n---*/\nimport "./__entry__.js";\n',
        "test/mod/__entry__.js": "export const collision = 1;\n",
    }
    for relative, text in files.items():
        path = repo / "JSTests" / "test262" / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
    subprocess.run(["git", "config", "user.email", "runner@example.test"], cwd=repo, check=True)
    subprocess.run(["git", "config", "user.name", "runner"], cwd=repo, check=True)
    subprocess.run(["git", "add", "."], cwd=repo, check=True)
    subprocess.run(["git", "commit", "-qm", "fixture"], cwd=repo, check=True)
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()


def test_blob_store() -> None:
    with tempfile.TemporaryDirectory(prefix="runner-selftest-") as tmp:
        root = pathlib.Path(tmp)
        revision = make_repo(root)
        store = runner.BlobStore(str(root / "webkit"), revision=revision)
        missing = store.prefetch_harness()
        check(not missing, "harness prefetch")
        check(store.batch_calls == 1, "harness uses one batch")
        check(store.read("harness/sta.js").startswith(b"function Test262Error"), "harness content")
        check(store.batch_calls == 1, "read is a cache hit")

        missing = store.prefetch(["test/one.js", "test/missing.js", "test/two.js"])
        check(missing == {"test/missing.js"}, "missing middle path")
        check(store.read("test/one.js") == b"/*---\n---*/\nvar one = 1;\n", "first neighbour")
        check(store.read("test/two.js") == b"/*---\n---*/\nvar two = 2;\n", "second neighbour")

        before = store.batch_calls
        missing = store.prefetch_cases(["test/good.js"])
        check(not missing, "include prefetch")
        check(store.read("harness/extra.js") == b"var extra = 1;\n", "include content")
        check(store.batch_calls == before + 2, "sources and includes use one batch each")

        missing = store.prefetch_cases(["test/missing-include.js"])
        check(missing == {"harness/not-there.js"}, "missing include named")
        check(
            store.prefetch_cases(["test/missing-include.js"]) == {"harness/not-there.js"},
            "missing include remains named on a repeated prefetch",
        )
        check("--no-lazy-fetch" in runner.BlobStore.GIT_FLAGS, "lazy fetch disabled")

        entry = store.read("test/mod/entry.js")
        links = runner.module_links(store, entry, "test/mod/entry.js")
        check(sorted(links) == ["dep.js"], "module link id")
        check(links["dep.js"] == b"export const value = 42;\n", "module link content")
        try:
            runner.module_links(store, store.read("test/mod/bare.js"), "test/mod/bare.js")
            check(False, "bare module specifier rejected")
        except runner.ModuleLinkError as error:
            check(error.kind == "unsupported", "bare specifier host gap")
        try:
            runner.module_links(store, store.read("test/mod/outside.js"), "test/mod/outside.js")
            check(False, "outside module dependency rejected")
        except runner.ModuleLinkError as error:
            check(error.kind == "unsupported", "outside dependency host gap")
        try:
            runner.module_links(store, store.read("test/mod/missing.js"), "test/mod/missing.js")
            check(False, "missing module dependency rejected")
        except runner.ModuleLinkError as error:
            check(error.kind == "missing-blob", "missing module dependency")

        check(
            runner.module_specifiers(store.read("test/mod/commented.js")) == [],
            "comments, strings and regex do not create imports",
        )
        self_links = runner.module_links(store, store.read("test/mod/self.js"), "test/mod/self.js")
        check(sorted(self_links) == ["self.js"], "self identity linked once")
        rewritten = runner.rewrite_entry_refs(
            b'import "./self.js";\n',
            "test/mod/self.js",
            "test/mod/self.js",
            "self.js",
        )
        check(b'./main.js' in rewritten, "Rust entry self import rewritten")
        nested_entry = b'import "../entry.js";\n'
        nested_rewritten = runner.rewrite_entry_refs(
            nested_entry,
            "test/mod/nested/fixtures/leaf.js",
            "test/mod/nested/entry.js",
            "fixtures/leaf.js",
        )
        check(b'../main.js' in nested_rewritten, "Rust linked entry import rewritten")
        implicit = runner.module_links(
            store, store.read("test/mod/implicit-a.js"), "test/mod/implicit-a.js"
        )
        check(
            sorted(implicit) == ["implicit-a.js", "implicit-b.js"],
            "implicit .js alias cycle canonicalized",
        )
        nested = runner.module_links(
            store, store.read("test/mod/nested/entry.js"), "test/mod/nested/entry.js"
        )
        check(sorted(nested) == ["fixtures/leaf.js"], "nested fixture linked")
        try:
            runner.module_links(
                store, store.read("test/mod/outside-suite.js"), "test/mod/outside-suite.js"
            )
            check(False, "outside-suite dependency rejected")
        except runner.ModuleLinkError as error:
            check(error.kind == "unsupported", "outside-suite dependency host gap")
        try:
            runner.module_links(
                store, store.read("test/mod/dynamic.js"), "test/mod/dynamic.js"
            )
            check(False, "nonliteral dynamic import rejected")
        except runner.ModuleLinkError as error:
            check(error.kind == "unsupported", "nonliteral dynamic import host gap")
        try:
            runner.module_links(
                store, store.read("test/mod/entry.js"), "test/mod/entry.js", max_modules=0
            )
            check(False, "module bound enforced")
        except runner.ModuleLinkError as error:
            check(error.kind == "unsupported", "module bound host gap")
        try:
            runner.module_links(
                store, store.read("test/mod/nested/entry.js"), "test/mod/nested/entry.js", max_depth=0
            )
            check(False, "module depth bound enforced")
        except runner.ModuleLinkError as error:
            check(error.kind == "unsupported", "module depth host gap")
        collision = runner.module_links(
            store, store.read("test/mod/entry-collision.js"), "test/mod/entry-collision.js"
        )
        check(sorted(collision) == ["__entry__.js"], "entry-like fixture is ordinary")

        rows = runner.run_case(
            store, "test/mod/missing.js", "/bin/true", "/bin/true", root, 2, set()
        )
        check(rows[0]["status"] == "missing-blob", "missing dependency is not a pass")
        rows = runner.run_case(
            store, "test/mod/bare.js", "/bin/true", "/bin/true", root, 2, set()
        )
        check(rows[0]["status"] == "unsupported", "bare dependency is host gap")
        check(
            not runner.positive_ok(result(0), False, True),
            "module success requires execution marker",
        )
        check(
            runner.positive_ok(result(0, stdout=runner.STARTED), False, True),
            "module execution marker accepted",
        )
        source = store.read("test/missing-include.js")
        code, failure = runner.assemble(store, source, runner.parse_metadata(source), "sloppy")
        check(code == b"" and failure == "harness/not-there.js", "assemble reports missing include")
        check(store.read("harness/sta.js").startswith(b"function Test262Error"), "harness intact after miss")

        bounded = runner.BlobStore(str(root / "webkit"), revision=revision, max_bytes=64, max_entries=2)
        bounded.prefetch(["test/one.js", "test/two.js", "test/good.js"])
        check(bounded.cache_bytes <= 64 or len(bounded.cache) <= 2, "cache bounded")
        check(bounded.read("test/one.js") == b"/*---\n---*/\nvar one = 1;\n", "evicted content refetches")
        check(bounded.batch_calls >= 2, "bounded cache refetches")


def test_exclusion_regression() -> None:
    meta = runner.parse_metadata(source("features: [Temporal]"))
    reason = runner.unsupported_reason(meta, {"Temporal"})
    check(reason is not None, "excluded case has a reason")
    check(runner.exclusion_status(reason) == "excluded", "excluded status")
    check(runner.exclusion_status(reason) != "pass", "excluded case is never a pass")
    check(runner.unsupported_reason(meta, set()) is None, "default attempts Temporal")
    check("Intl.Segmenter" not in runner.TRIAGE_EXCLUSIONS, "Segmenter not stale")
    check("Intl.DisplayNames" not in runner.TRIAGE_EXCLUSIONS, "DisplayNames not stale")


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
    test_exclusion_regression()
    test_blob_store()
    test_async_markers()
    print("runner_selftest: all checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
