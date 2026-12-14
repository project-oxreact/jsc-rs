#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Verify the public C umbrella names are present in the candidate library.

Preprocess the pinned JavaScriptCore umbrella header, collect every `JS...`
function-like name plus the empty class definition, and compare it with the
dynamic symbols of the candidate `libjsc_rs.so`. A missing public name is a
hard failure; extra dynamic symbols are reported but do not fail.

Exit status: 0 all public names exported, 1 a public name is missing,
2 unusable input.
"""

from __future__ import annotations

import argparse
import csv
import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
EXPORTS_VERSION = "1.0"


def fail(message: str, code: int = 2) -> "NoReturn":
    print(f"exports: {message}", file=sys.stderr)
    raise SystemExit(code)


def candidate_library() -> pathlib.Path:
    target = pathlib.Path(
        os.environ.get("CARGO_TARGET_DIR", HERE.parent.parent / "target")
    )
    profile = os.environ.get("PARITY_PROFILE", "release")
    return target / profile / "libjsc_rs.so"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--headers",
        default=os.environ.get("WEBKIT_RELEASE", "") + "/JavaScriptCore/Headers"
        if os.environ.get("WEBKIT_RELEASE")
        else "",
        help="directory holding JavaScriptCore/JavaScript.h",
    )
    parser.add_argument("--library", default=str(candidate_library()))
    parser.add_argument("--output", help="write the per-name TSV here")
    parser.add_argument("--json", help="write the summary JSON here")
    options = parser.parse_args()

    if not options.headers:
        fail("pass --headers or set WEBKIT_RELEASE")
    headers = pathlib.Path(options.headers)
    umbrella = headers / "JavaScriptCore" / "JavaScript.h"
    if not umbrella.is_file():
        fail(f"umbrella header not found: {umbrella}")
    library = pathlib.Path(options.library)
    if not library.is_file():
        fail(f"candidate library not found: {library}")

    try:
        preprocessed = subprocess.run(
            [
                "cc",
                "-E",
                "-P",
                "-x",
                "c",
                "-I",
                str(headers),
                "-",
            ],
            input=b"#include <JavaScriptCore/JavaScript.h>\n",
            capture_output=True,
            check=True,
            timeout=60,
        ).stdout.decode("utf-8", "replace")
    except (OSError, subprocess.SubprocessError) as error:
        fail(f"failed to preprocess the umbrella header: {error}")

    public = set(re.findall(r"\b(JS[A-Za-z0-9_]+)\s*\(", preprocessed))
    public -= {"JSValueRef", "JSObjectRef", "JSStringRef"}
    if "kJSClassDefinitionEmpty" in preprocessed:
        public.add("kJSClassDefinitionEmpty")

    try:
        nm = subprocess.run(
            ["nm", "-D", "--defined-only", str(library)],
            capture_output=True,
            text=True,
            check=True,
            timeout=60,
        ).stdout
    except (OSError, subprocess.SubprocessError) as error:
        fail(f"failed to read dynamic symbols: {error}")
    symbols = {
        line.split()[-1]
        for line in nm.splitlines()
        if line.strip() and len(line.split()) >= 3
    }

    missing = sorted(public - symbols)
    extra = sorted(symbols - public)
    rows = [
        {
            "name": name,
            "public_umbrella": int(name in public),
            "dynamic_symbol": int(name in symbols),
        }
        for name in sorted(public | symbols)
    ]
    if options.output:
        with open(options.output, "w", encoding="utf-8", newline="") as handle:
            writer = csv.DictWriter(
                handle, fieldnames=["name", "public_umbrella", "dynamic_symbol"],
                delimiter="\t", lineterminator="\n",
            )
            writer.writeheader()
            writer.writerows(rows)

    summary = {
        "kind": "exports",
        "exports_version": EXPORTS_VERSION,
        "headers": str(headers),
        "library": str(library),
        "public": len(public),
        "dynamic": len(symbols),
        "missing": missing,
        "extra": extra,
        "ok": not missing,
    }
    if options.json:
        import json

        pathlib.Path(options.json).write_text(
            json.dumps(summary, indent=2) + "\n", encoding="utf-8"
        )
    print(
        f"exports: public={len(public)} dynamic={len(symbols)} "
        f"missing={len(missing)} extra={len(extra)}",
        file=sys.stderr,
    )
    for name in missing:
        print(f"exports: MISSING {name}", file=sys.stderr)
    return 0 if not missing else 1


if __name__ == "__main__":
    raise SystemExit(main())
