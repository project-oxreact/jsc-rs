#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Classifier controls for the upstream JS suite runner."""
from __future__ import annotations
import pathlib, sys
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import upstream_suite as u

def result(exit_code=0, out=b"", err=b"", timeout=False):
    return {
        "exit": exit_code, "timeout": timeout,
        "stdout_sha256": u.digest(out), "stderr_sha256": u.digest(err),
        "normalized_stdout_sha256": u.digest(u.normalize(out)),
        "normalized_stderr_sha256": u.digest(u.normalize(err)),
        "observable_error": bool(u.ERROR_RE.search(out + err)),
        "stdout_tail": out.decode("utf-8", "replace")[-160:],
        "stderr_tail": err.decode("utf-8", "replace")[-240:],
    }

def check(condition, message):
    if not condition:
        print(f"upstream_selftest: FAIL: {message}", file=sys.stderr)
        raise SystemExit(1)

def main():
    check(u.classify(result(out=b"x\n"), result(out=b"x\n")) == "pass", "matching output")
    check(u.classify(result(), result()) == "exit-only", "silent both zero is exit-only")
    check(u.classify(result(out=b"### TIME: 3 ms\n"), result(out=b"### TIME: 1056 ms\n")) == "timing-only", "timing-only")
    check(u.classify(result(out=b""), result(out=b"Module loading should not have failed: TypeError: No module loader for this script\n")) == "output-mismatch", "observable error mismatch")
    check(u.classify(result(0), result(1, err=b"Unsupported opcode")) == "rust-unsupported", "rust unsupported")
    check(u.classify(result(0), result(124, timeout=True)) == "timeout", "timeout")
    check(u.classify(result(1), result(1)) == "both-fail", "both fail")
    print("upstream_selftest: all checks passed")
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
