#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Run a materialized upstream JSC JS suite against native and Rust shells.

This is a diagnostic suite runner, not a pass/fail certification. It records
exit, timeout, stdout/stderr hashes and budget/unsupported diagnostics for
every file. Files are executed from the suite root so relative `load` calls
resolve; SunSpider can supply a prelude for its WScript shim.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import pathlib
import re
import subprocess
import tempfile
import uuid


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


TIMING_RE = re.compile(rb"(?m)^(### TIME:)\s*\d+\s*ms\s*$")
ERROR_RE = re.compile(
    rb"Exception:|Execution error:|Unsupported|RUNTIME ERROR|Module loading should not have failed|\bFAIL:", re.I
)


def normalize(data: bytes) -> bytes:
    """Normalize timing-only diagnostics (SunSpider ### TIME lines)."""
    return TIMING_RE.sub(rb"\1 <ms> ms", data)


def run(engine: str, path: pathlib.Path, cwd: pathlib.Path, timeout: int, prelude: bytes | None) -> dict:
    source_path = path
    temporary = None
    if prelude is not None:
        temporary = pathlib.Path(tempfile.gettempdir()) / f"upstream-{uuid.uuid4().hex}.js"
        temporary.write_bytes(prelude + b"\n" + path.read_bytes())
        source_path = temporary
    try:
        process = subprocess.run(
            [engine, str(source_path)],
            cwd=cwd,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=timeout,
            env={**os.environ, "TZ": "UTC", "LANG": "C.UTF-8", "LC_ALL": "C.UTF-8"},
        )
        return {
            "exit": process.returncode,
            "timeout": False,
            "stdout_sha256": digest(process.stdout),
            "stderr_sha256": digest(process.stderr),
            "normalized_stdout_sha256": digest(normalize(process.stdout)),
            "normalized_stderr_sha256": digest(normalize(process.stderr)),
            "observable_error": bool(ERROR_RE.search(process.stdout + process.stderr)),
            "stdout_tail": process.stdout.decode("utf-8", "replace")[-160:],
            "stderr_tail": process.stderr.decode("utf-8", "replace")[-240:],
        }
    except subprocess.TimeoutExpired as expired:
        return {
            "exit": 124,
            "timeout": True,
            "stdout_sha256": digest(expired.stdout or b""),
            "stderr_sha256": digest(expired.stderr or b""),
            "normalized_stdout_sha256": digest(normalize(expired.stdout or b"")),
            "normalized_stderr_sha256": digest(normalize(expired.stderr or b"")),
            "observable_error": bool(ERROR_RE.search((expired.stdout or b"") + (expired.stderr or b""))),
            "stdout_tail": (expired.stdout or b"").decode("utf-8", "replace")[-160:],
            "stderr_tail": (expired.stderr or b"").decode("utf-8", "replace")[-240:],
        }
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def classify(native: dict, rust: dict) -> str:
    if native["timeout"] or rust["timeout"]:
        return "timeout"
    if native["exit"] == 0 and rust["exit"] == 0:
        same_raw = (
            native["stdout_sha256"] == rust["stdout_sha256"]
            and native["stderr_sha256"] == rust["stderr_sha256"]
        )
        same_norm = (
            native.get("normalized_stdout_sha256", native["stdout_sha256"])
            == rust.get("normalized_stdout_sha256", rust["stdout_sha256"])
            and native.get("normalized_stderr_sha256", native["stderr_sha256"])
            == rust.get("normalized_stderr_sha256", rust["stderr_sha256"])
        )
        if not same_norm:
            return "output-mismatch"
        if not same_raw:
            return "timing-only"
        if not native.get("stdout_tail") and not native.get("stderr_tail"):
            return "exit-only"
        return "pass"
    if native["exit"] == 0:
        if "unsupported" in (rust.get("stderr_tail") or "").lower():
            return "rust-unsupported"
        return "rust-fail"
    if rust["exit"] == 0:
        return "native-disagreement"
    return "both-fail"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True)
    parser.add_argument("--native", required=True)
    parser.add_argument("--rust", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--json", required=True)
    parser.add_argument("--timeout", type=int, default=5)
    parser.add_argument("--workers", type=int, default=1)
    parser.add_argument("--prelude")
    options = parser.parse_args()
    root = pathlib.Path(options.root).resolve()
    files = sorted(path for path in root.rglob("*.js") if path.is_file())
    prelude = pathlib.Path(options.prelude).read_bytes() if options.prelude else None
    rows = []

    def work(path: pathlib.Path) -> dict:
        native = run(options.native, path, root, options.timeout, prelude)
        rust = run(options.rust, path, root, options.timeout, prelude)
        return {
            "path": str(path.relative_to(root)),
            "status": classify(native, rust),
            "native_exit": native["exit"],
            "rust_exit": rust["exit"],
            "native_timeout": native["timeout"],
            "rust_timeout": rust["timeout"],
            "native_stdout_sha256": native["stdout_sha256"],
            "rust_stdout_sha256": rust["stdout_sha256"],
            "native_stderr_sha256": native["stderr_sha256"],
            "rust_stderr_sha256": rust["stderr_sha256"],
            "native_normalized_stdout_sha256": native["normalized_stdout_sha256"],
            "rust_normalized_stdout_sha256": rust["normalized_stdout_sha256"],
            "native_normalized_stderr_sha256": native["normalized_stderr_sha256"],
            "rust_normalized_stderr_sha256": rust["normalized_stderr_sha256"],
            "native_observable_error": native["observable_error"],
            "rust_observable_error": rust["observable_error"],
            "output_equal": (
                native["stdout_sha256"] == rust["stdout_sha256"]
                and native["stderr_sha256"] == rust["stderr_sha256"]
            ),
            "native_tail": native["stderr_tail"] or native["stdout_tail"],
            "rust_tail": rust["stderr_tail"] or rust["stdout_tail"],
        }

    if options.workers == 1:
        rows = [work(path) for path in files]
    else:
        with concurrent.futures.ThreadPoolExecutor(max_workers=options.workers) as pool:
            rows = list(pool.map(work, files))
    counts = {}
    for row in rows:
        counts[row["status"]] = counts.get(row["status"], 0) + 1
    out = pathlib.Path(options.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    with open(out, "w", encoding="utf-8", newline="") as handle:
        import csv

        writer = csv.DictWriter(handle, fieldnames=list(rows[0]) if rows else ["path"], delimiter="\t", lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    pathlib.Path(options.json).write_text(
        json.dumps({"kind": "upstream-suite", "root": str(root), "files": len(files), "status_counts": counts, "rows": rows}, indent=2) + "\n",
        encoding="utf-8",
    )
    print(f"upstream: files={len(files)} " + " ".join(f"{k}={v}" for k, v in sorted(counts.items())), file=os.sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
