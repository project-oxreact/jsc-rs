#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Behaviour gate for jsc-rs against the pinned native JavaScriptCore shell.

Each case runs the reference wrapper and the candidate executable in separate
processes. A case passes only when the normalized exit status, stdout and
stderr are byte-identical. Positive cases additionally require the reference
to exit successfully; a reference crash, timeout or missing binary is a red
case, never a skip.

The gate refuses to run without the full case set. `REQUIRED_CASES` is the
number of recorded baseline cases; a truncated file, an empty file, duplicate
names or a case whose expectation is missing makes the gate exit with status 2
instead of reporting a vacuous pass.

Version 2 adds the recorded tier matrix: every case runs through the
interpreter, Baseline, DFG, FTL and automatic tier selectors, giving the
recorded 55 pairs. The reference is recorded once per case without candidate
tier flags; a flag alone never proves tier entry, so the matrix compares
observable behaviour only.

Exit status: 0 all cases green, 1 at least one red case, 2 unusable input.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import platform
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
GATE_VERSION = "2.0"
NORMALIZATION = "identity-v1"
REQUIRED_CASES = 11
DEFAULT_TIMEOUT = 30
# Recorded execution modes. The reference is always run without these flags.
MODES = (
    ("interpreter", ("--no-jit",)),
    ("baseline", ("--baseline-jit",)),
    ("dfg", ("--dfg-tier",)),
    ("ftl", ("--ftl-jit",)),
    ("auto", ("--auto-jit",)),
)
MODE_IDS = tuple(name for name, _ in MODES)
CHILD_ENV = {
    "TZ": "UTC",
    "LANG": "C.UTF-8",
    "LC_ALL": "C.UTF-8",
    "LANGUAGE": "",
}
LOCALE_PREFIXES = ("LC_", "LANG", "LANGUAGE")


def fail(message: str, code: int = 2) -> "NoReturn":
    print(f"gate: {message}", file=sys.stderr)
    raise SystemExit(code)


def sha256(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def identify(path: str | os.PathLike[str]) -> dict:
    resolved = pathlib.Path(path).resolve()
    record = {
        "path": str(path),
        "resolved": str(resolved),
        "exists": resolved.is_file(),
        "profile_dir": str(resolved.parent),
    }
    if record["exists"]:
        record["sha256"] = sha256(resolved)
        record["size"] = resolved.stat().st_size
    return record


def child_environment() -> dict:
    env = {
        key: value
        for key, value in os.environ.items()
        if not key.startswith(LOCALE_PREFIXES)
    }
    env.update(CHILD_ENV)
    return env


def load_cases(path: pathlib.Path) -> list[dict]:
    if not path.is_file():
        fail(f"case file not found: {path}")
    cases = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError as error:
            fail(f"{path}:{number}: invalid JSON: {error}")
        if not isinstance(row, dict):
            fail(f"{path}:{number}: case must be an object")
        name = row.get("name")
        args = row.get("args")
        source = row.get("source")
        if not isinstance(name, str) or not name:
            fail(f"{path}:{number}: case needs a name")
        if not isinstance(args, list) or not args or not all(
            isinstance(arg, str) for arg in args
        ):
            fail(f"{path}:{number}: case {name!r} needs a non-empty string args list")
        if not isinstance(source, str):
            fail(f"{path}:{number}: case {name!r} needs a source string")
        if row.get("positive") is not True and row.get("positive") is not False:
            fail(f"{path}:{number}: case {name!r} needs a boolean positive flag")
        # Fail closed when the executed inline source differs from the recorded
        # source. A typo in one field would otherwise certify the wrong program.
        if "-e" in args:
            index = args.index("-e")
            if index + 1 >= len(args):
                fail(f"{path}:{number}: case {name!r} has -e without a source")
            if args[index + 1] != source:
                fail(
                    f"{path}:{number}: case {name!r} source does not match its "
                    "-e argument"
                )
        timeout = row.setdefault("timeout", DEFAULT_TIMEOUT)
        if not isinstance(timeout, int) or isinstance(timeout, bool) or timeout <= 0:
            fail(f"{path}:{number}: case {name!r} needs a positive integer timeout")
        cases.append(row)

    # No vacuous pass: reject empty input, duplicate names, and a short set.
    if not cases:
        fail(f"zero cases in {path}; refusing to report parity")
    names = [case["name"] for case in cases]
    duplicates = sorted({name for name in names if names.count(name) > 1})
    if duplicates:
        fail(f"duplicate case names: {', '.join(duplicates)}")
    if len(cases) < REQUIRED_CASES:
        fail(
            f"{len(cases)} cases in {path}; at least {REQUIRED_CASES} baseline cases "
            "are required"
        )
    return cases


def load_expected(path: pathlib.Path, cases: list[dict], modes: str) -> dict:
    if not path.is_file():
        fail(f"expected file not found: {path}")
    expected = {}
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError as error:
            fail(f"{path}:{number}: invalid JSON: {error}")
        name = row.get("case", row.get("name"))
        mode = row.get("mode", "interpreter")
        reference = row.get("ref")
        if not isinstance(name, str) or not isinstance(reference, list):
            fail(f"{path}:{number}: expected rows need case and ref")
        if len(reference) != 3:
            fail(f"{path}:{number}: ref must hold status, stdout hex, stderr hex")
        if mode not in MODE_IDS:
            fail(f"{path}:{number}: unknown mode {mode!r}")
        if modes == "single" and mode != "interpreter":
            fail(f"{path}:{number}: single mode cannot carry mode {mode!r}")
        key = (name, mode)
        if key in expected:
            fail(f"{path}:{number}: duplicate expected case {name!r} mode {mode!r}")
        expected[key] = reference
    if not expected:
        fail(f"zero expected rows in {path}; refusing a vacuous replay")
    required = (
        [(case["name"], mode) for case in cases for mode in MODE_IDS]
        if modes == "matrix"
        else [(case["name"], "interpreter") for case in cases]
    )
    missing = [key for key in required if key not in expected]
    if missing:
        fail(
            "expected file is missing cases: "
            + ", ".join(f"{name}[{mode}]" for name, mode in missing)
        )
    extras = sorted(set(expected) - set(required))
    if extras:
        fail(
            "expected file has rows outside the case set: "
            + ", ".join(f"{name}[{mode}]" for name, mode in extras)
        )
    return expected


def normalize(status: object, stdout: bytes, stderr: bytes) -> list:
    """identity-v1: no byte rewriting. A new rule needs a new version."""
    return [status, stdout.hex(), stderr.hex()]


def run(argv: list[str], timeout: int) -> dict:
    started = time.monotonic()
    try:
        process = subprocess.run(
            argv,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=timeout,
            env=child_environment(),
        )
        status: object = process.returncode
        stdout = process.stdout
        stderr = process.stderr
        state = "exit"
    except subprocess.TimeoutExpired as expired:
        status = "timeout"
        stdout = expired.stdout or b""
        stderr = expired.stderr or b""
        state = "timeout"
    except FileNotFoundError:
        status = "missing"
        stdout = b""
        stderr = b""
        state = "missing"
    elapsed = round(time.monotonic() - started, 3)
    return {
        "argv": argv,
        "state": state,
        "status": status,
        "stdout": stdout,
        "stderr": stderr,
        "seconds": elapsed,
    }


def detect_icu(binary: str | None) -> dict:
    if not binary:
        return {"shared": [], "icuinfo": None}
    record: dict = {"shared": [], "icuinfo": None}
    try:
        linked = subprocess.run(
            ["ldd", binary], capture_output=True, text=True, timeout=10
        )
        record["shared"] = sorted(
            {
                token.split("=>")[0].strip()
                for line in linked.stdout.splitlines()
                for token in line.split()
                if token.startswith("libicu") or token.startswith("libJavaScriptCore")
            }
        )
    except (OSError, subprocess.TimeoutExpired):
        record["shared"] = []
    try:
        info = subprocess.run(
            ["icuinfo"], capture_output=True, text=True, timeout=10
        )
        if info.returncode == 0:
            record["icuinfo"] = info.stdout.strip().splitlines()[:4]
    except (OSError, subprocess.TimeoutExpired):
        pass
    return record


def rustc_version() -> str | None:
    try:
        result = subprocess.run(
            ["rustc", "--version"], capture_output=True, text=True, timeout=10
        )
        return result.stdout.strip() if result.returncode == 0 else None
    except (OSError, subprocess.TimeoutExpired):
        return None


def uname() -> str:
    return " ".join(
        [
            platform.system(),
            platform.machine(),
            platform.release(),
        ]
    )


def check_pin(pin: dict, native_binary: str | None, native_library: str | None) -> None:
    if not native_binary:
        fail("--native-binary is required with a pin file")
    actual = identify(native_binary)
    if not actual["exists"]:
        fail(f"pinned native binary is missing: {native_binary}")
    if actual["sha256"] != pin.get("native_binary_sha256"):
        fail(
            "native binary does not match webkit-pin.json: "
            f"{actual['sha256']} != {pin.get('native_binary_sha256')}; "
            "capture a new baseline before updating the pin"
        )
    if native_library:
        library = identify(native_library)
        if not library["exists"]:
            fail(f"native library is missing: {native_library}")
        pinned_library = pin.get("native_library_sha256")
        if pinned_library and library["sha256"] != pinned_library:
            fail(
                "native library does not match webkit-pin.json: "
                f"{library['sha256']} != {pinned_library}"
            )
    revision = pin.get("webkit_revision")
    source = os.environ.get(pin.get("webkit_source_env", "WEBKIT_SOURCE"))
    if revision and source:
        try:
            head = subprocess.run(
                ["git", "-C", source, "rev-parse", "HEAD"],
                capture_output=True,
                text=True,
                timeout=20,
            )
            if head.returncode == 0 and head.stdout.strip() != revision:
                fail(
                    f"WEBKIT_SOURCE is at {head.stdout.strip()}, expected {revision}"
                )
        except (OSError, subprocess.TimeoutExpired):
            pass


def verify_candidate_profile(candidate_binary: str, candidate_library: str | None) -> dict | None:
    """Require the shell and engine library to come from one profile directory.

    The recorded debug/release split allowed a release shell and a stale debug
    library in one report. A missing or foreign library is unusable input, not
    a red case.
    """
    shell = identify(candidate_binary)
    if not shell["exists"]:
        fail(f"candidate binary is missing: {candidate_binary}")
    if not candidate_library:
        return None
    library = identify(candidate_library)
    if not library["exists"]:
        fail(f"candidate library is missing: {candidate_library}")
    if library["profile_dir"] != shell["profile_dir"]:
        fail(
            "candidate shell and library come from different profiles: "
            f"{shell['profile_dir']} != {library['profile_dir']}"
        )
    return library


def case_flags(args: list[str]) -> list[str]:
    flags = []
    for arg in args:
        if arg == "-e":
            break
        flags.append(arg)
    return flags


def as_text(data: str) -> str:
    return data.decode("utf-8", "backslashreplace")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cases", default=str(HERE / "cases.jsonl"))
    parser.add_argument("--native", required=True, help="bounded reference wrapper")
    parser.add_argument("--native-binary", help="reference jsc binary behind the wrapper")
    parser.add_argument("--native-library", help="reference engine library to audit")
    parser.add_argument("--candidate", required=True, help="candidate jsc executable")
    parser.add_argument("--candidate-binary", help="binary behind a candidate wrapper")
    parser.add_argument(
        "--candidate-library",
        help="candidate engine library; must share the binary's profile directory",
    )
    parser.add_argument("--expected", help="replay against recorded ref rows")
    parser.add_argument("--pin", default=str(HERE / "webkit-pin.json"))
    parser.add_argument("--no-pin", action="store_true", help="skip the pin check")
    parser.add_argument(
        "--modes",
        choices=("single", "matrix"),
        default="single",
        help="single runs each case once; matrix runs the five recorded tier modes",
    )
    parser.add_argument("--ledger", help="write per-case records with full metadata")
    parser.add_argument("--summary", help="write the aggregate summary JSON")
    parser.add_argument("--timeout", type=int, default=DEFAULT_TIMEOUT)
    parser.add_argument(
        "--allow-red",
        action="store_true",
        help="report red cases without failing the process (never use in CI)",
    )
    options = parser.parse_args()

    if options.timeout <= 0:
        fail("--timeout must be positive")

    cases_path = pathlib.Path(options.cases)
    cases = load_cases(cases_path)

    native_binary = options.native_binary
    pin = None
    if not options.no_pin:
        pin_path = pathlib.Path(options.pin)
        if not pin_path.is_file():
            fail(f"pin file not found: {pin_path}; pass --no-pin only for self-tests")
        pin = json.loads(pin_path.read_text(encoding="utf-8"))
        check_pin(pin, native_binary, options.native_library)
        if pin.get("case_count") != len(cases) or sorted(
            pin.get("case_set", [])
        ) != sorted(case["name"] for case in cases):
            fail("case set does not match webkit-pin.json; update the pin deliberately")

    expected = None
    if options.expected:
        expected = load_expected(
            pathlib.Path(options.expected), cases, options.modes
        )

    candidate_binary = options.candidate_binary or options.candidate
    candidate_library = verify_candidate_profile(
        candidate_binary, options.candidate_library
    )
    binaries = {
        "native_wrapper": identify(options.native),
        "native_binary": identify(native_binary) if native_binary else None,
        "native_library": identify(options.native_library)
        if options.native_library
        else None,
        "candidate": identify(candidate_binary),
        "candidate_library": candidate_library,
    }
    same_binary = bool(
        binaries["native_binary"]
        and binaries["native_binary"].get("sha256") == binaries["candidate"].get("sha256")
    )

    modes = MODES if options.modes == "matrix" else (MODES[0],)
    meta = {
        "kind": "meta",
        "gate_version": GATE_VERSION,
        "normalization": {
            "id": NORMALIZATION,
            "rule": "No bytes are rewritten; status, stdout and stderr match exactly.",
        },
        "required_cases": REQUIRED_CASES,
        "case_file": str(cases_path),
        "case_count": len(cases),
        "modes": [name for name, _ in modes],
        "pairs_per_case": len(modes),
        "mode": "replay" if expected is not None else "native",
        "webkit_revision": (pin or {}).get(
            "webkit_revision", os.environ.get("PARITY_WEBKIT_REVISION")
        ),
        "environment": dict(CHILD_ENV),
        "inherited_locale_variables_removed": True,
        "binaries": binaries,
        "same_reference_and_candidate_binary": same_binary,
        "icu": detect_icu(native_binary),
        "candidate_icu": detect_icu(candidate_binary),
        "runtime": {
            "python": platform.python_version(),
            "rustc": rustc_version(),
            "uname": uname(),
        },
        "command": [sys.executable, *sys.argv],
        "started_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }

    ledger = []
    pairs = []
    red = []
    reference_failures = []
    for case in cases:
        timeout = int(case.get("timeout", options.timeout))
        if expected is None:
            reference_run = run([options.native, *case["args"]], timeout)
            reference = normalize(
                reference_run["status"],
                reference_run["stdout"],
                reference_run["stderr"],
            )
        else:
            reference = expected[(case["name"], "interpreter")]
            reference_run = None
        positive = bool(case.get("positive"))
        reference_ok = (not positive) or reference[0] == 0
        if not reference_ok:
            reference_failures.append(case["name"])

        for mode, flags in modes:
            if expected is not None:
                reference = expected[(case["name"], mode)]
                reference_ok = (not positive) or reference[0] == 0
            candidate_run = run(
                [options.candidate, *flags, *case["args"]], timeout
            )
            candidate = normalize(
                candidate_run["status"],
                candidate_run["stdout"],
                candidate_run["stderr"],
            )
            ok = reference_ok and reference == candidate
            label = case["name"] if len(modes) == 1 else f"{case['name']}[{mode}]"
            if not ok:
                red.append(label)

            pairs.append(
                {
                    "case": case["name"],
                    "mode": mode,
                    "flags": list(flags),
                    "source": case["source"],
                    "ref": reference,
                    "got": candidate,
                    "ok": ok,
                }
            )
            if options.ledger:
                ledger.append(
                    {
                        "kind": "case",
                        "case": case["name"],
                        "mode": mode,
                        "positive": positive,
                        "note": case.get("note"),
                        "args": case["args"],
                        "flags": list(flags) + case_flags(case["args"]),
                        "source": case["source"],
                        "normalization": NORMALIZATION,
                        "reference": reference,
                        "candidate": candidate,
                        "reference_run": None
                        if reference_run is None
                        else {
                            "argv": reference_run["argv"],
                            "state": reference_run["state"],
                            "status": reference_run["status"],
                            "exit": reference_run["status"]
                            if isinstance(reference_run["status"], int)
                            else None,
                            "stdout_hex": reference_run["stdout"].hex(),
                            "stdout": as_text(reference_run["stdout"]),
                            "stderr_hex": reference_run["stderr"].hex(),
                            "stderr": as_text(reference_run["stderr"]),
                            "seconds": reference_run["seconds"],
                        },
                        "candidate_run": {
                            "argv": candidate_run["argv"],
                            "state": candidate_run["state"],
                            "status": candidate_run["status"],
                            "exit": candidate_run["status"]
                            if isinstance(candidate_run["status"], int)
                            else None,
                            "stdout_hex": candidate_run["stdout"].hex(),
                            "stdout": as_text(candidate_run["stdout"]),
                            "stderr_hex": candidate_run["stderr"].hex(),
                            "stderr": as_text(candidate_run["stderr"]),
                            "seconds": candidate_run["seconds"],
                        },
                        "ok": ok,
                    }
                )

    required_pairs = len(cases) * len(modes)
    if len(pairs) != required_pairs or not pairs:
        fail(
            f"gate produced {len(pairs)} pairs, expected {required_pairs}; "
            "refusing to report parity"
        )

    summary = {
        "kind": "summary",
        "gate_version": GATE_VERSION,
        "normalization": NORMALIZATION,
        "mode": meta["mode"],
        "modes": meta["modes"],
        "cases": len(cases),
        "pairs_per_case": len(modes),
        "webkit_revision": meta["webkit_revision"],
        "total": len(pairs),
        "green": len(pairs) - len(red),
        "red": len(red),
        "red_cases": red,
        "reference_failures": reference_failures,
        "same_reference_and_candidate_binary": same_binary,
        "binaries": binaries,
        "environment": dict(CHILD_ENV),
    }

    for pair in pairs:
        print(json.dumps(pair, ensure_ascii=False))
    if options.ledger:
        with open(options.ledger, "w", encoding="utf-8") as handle:
            for row in ledger:
                handle.write(json.dumps(row, ensure_ascii=False) + "\n")
    if options.summary:
        with open(options.summary, "w", encoding="utf-8") as handle:
            handle.write(json.dumps(summary, ensure_ascii=False, indent=2) + "\n")

    print(
        f"gate: total={summary['total']} green={summary['green']} "
        f"red={summary['red']} mode={summary['mode']}",
        file=sys.stderr,
    )
    for name in red:
        print(f"gate: RED {name}", file=sys.stderr)
    if reference_failures:
        print(
            "gate: reference failed on positive cases: "
            + ", ".join(reference_failures),
            file=sys.stderr,
        )
    if same_binary:
        print(
            "gate: warning: reference and candidate are the same binary",
            file=sys.stderr,
        )

    if red and not options.allow_red:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
