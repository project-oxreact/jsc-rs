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
GATE_VERSION = "1.0"
NORMALIZATION = "identity-v1"
REQUIRED_CASES = 11
DEFAULT_TIMEOUT = 30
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
    record = {"path": str(path), "resolved": str(resolved), "exists": resolved.is_file()}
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
        row.setdefault("timeout", DEFAULT_TIMEOUT)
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


def load_expected(path: pathlib.Path, cases: list[dict]) -> dict[str, list]:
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
        reference = row.get("ref")
        if not isinstance(name, str) or not isinstance(reference, list):
            fail(f"{path}:{number}: expected rows need case and ref")
        if len(reference) != 3:
            fail(f"{path}:{number}: ref must hold status, stdout hex, stderr hex")
        if name in expected:
            fail(f"{path}:{number}: duplicate expected case {name!r}")
        expected[name] = reference
    if not expected:
        fail(f"zero expected rows in {path}; refusing a vacuous replay")
    missing = [case["name"] for case in cases if case["name"] not in expected]
    if missing:
        fail(f"expected file is missing cases: {', '.join(missing)}")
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


def check_pin(pin: dict, native_binary: str | None) -> None:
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
    parser.add_argument("--candidate", required=True, help="candidate jsc executable")
    parser.add_argument("--candidate-binary", help="binary behind a candidate wrapper")
    parser.add_argument("--expected", help="replay against recorded ref rows")
    parser.add_argument("--pin", default=str(HERE / "webkit-pin.json"))
    parser.add_argument("--no-pin", action="store_true", help="skip the pin check")
    parser.add_argument("--ledger", help="write per-case records with full metadata")
    parser.add_argument("--summary", help="write the aggregate summary JSON")
    parser.add_argument("--timeout", type=int, default=DEFAULT_TIMEOUT)
    parser.add_argument(
        "--allow-red",
        action="store_true",
        help="report red cases without failing the process (never use in CI)",
    )
    options = parser.parse_args()

    cases_path = pathlib.Path(options.cases)
    cases = load_cases(cases_path)

    native_binary = options.native_binary
    pin = None
    if not options.no_pin:
        pin_path = pathlib.Path(options.pin)
        if not pin_path.is_file():
            fail(f"pin file not found: {pin_path}; pass --no-pin only for self-tests")
        pin = json.loads(pin_path.read_text(encoding="utf-8"))
        check_pin(pin, native_binary)
        if pin.get("case_count") != len(cases) or sorted(
            pin.get("case_set", [])
        ) != sorted(case["name"] for case in cases):
            fail("case set does not match webkit-pin.json; update the pin deliberately")

    expected = None
    if options.expected:
        expected = load_expected(pathlib.Path(options.expected), cases)

    binaries = {
        "native_wrapper": identify(options.native),
        "native_binary": identify(native_binary) if native_binary else None,
        "candidate": identify(options.candidate_binary or options.candidate),
    }
    same_binary = bool(
        binaries["native_binary"]
        and binaries["native_binary"].get("sha256") == binaries["candidate"].get("sha256")
    )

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
        "mode": "replay" if expected is not None else "native",
        "webkit_revision": (pin or {}).get(
            "webkit_revision", os.environ.get("PARITY_WEBKIT_REVISION")
        ),
        "environment": dict(CHILD_ENV),
        "inherited_locale_variables_removed": True,
        "binaries": binaries,
        "same_reference_and_candidate_binary": same_binary,
        "icu": detect_icu(native_binary),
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
            reference = expected[case["name"]]
            reference_run = None
        candidate_run = run([options.candidate, *case["args"]], timeout)
        candidate = normalize(
            candidate_run["status"],
            candidate_run["stdout"],
            candidate_run["stderr"],
        )

        positive = bool(case.get("positive"))
        reference_ok = (not positive) or reference[0] == 0
        ok = reference_ok and reference == candidate
        if not reference_ok:
            reference_failures.append(case["name"])
        if not ok:
            red.append(case["name"])

        pairs.append(
            {
                "case": case["name"],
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
                    "positive": positive,
                    "note": case.get("note"),
                    "args": case["args"],
                    "flags": case_flags(case["args"]),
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

    if len(pairs) != len(cases) or not pairs:
        fail("gate produced no case records; refusing to report parity")

    summary = {
        "kind": "summary",
        "gate_version": GATE_VERSION,
        "normalization": NORMALIZATION,
        "mode": meta["mode"],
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
