#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Self-test for tools/parity/gate.py.

These checks prove the gate cannot pass vacuously and cannot pass a corrupted
expectation. Mechanics run on a synthetic eleven-case file where one
executable is both reference and candidate: the identity relation is the only
thing under test there. The real case file is checked structurally, never
executed as parity evidence. Real reference evidence comes from capture.sh.

Run from the repository root:
    python3 tools/parity/selftest.py --shell target/debug/jsc
"""

from __future__ import annotations

import argparse
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
GATE = HERE / "gate.py"
CASES = HERE / "cases.jsonl"
BASELINE_NAMES = {
    "computed",
    "key_reads",
    "key_order",
    "caller",
    "let",
    "names",
    "zip",
    "wasm_empty",
    "wasm_simd",
    "hot",
    "proxy",
}


def expect(condition: bool, message: str) -> None:
    if not condition:
        print(f"selftest: FAIL: {message}", file=sys.stderr)
        raise SystemExit(1)
    print(f"selftest: ok: {message}")


def run_gate(args: list[str]) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(GATE), *args],
        capture_output=True,
        text=True,
        timeout=300,
        cwd=HERE.parent.parent,
    )


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--shell", required=True, help="candidate jsc executable")
    parser.add_argument("--cases", default=str(CASES))
    parser.add_argument("--work")
    options = parser.parse_args()

    shell = str(pathlib.Path(options.shell).resolve())
    expect(pathlib.Path(shell).is_file(), f"candidate exists: {shell}")

    # The real case file is structure-checked here, not used as a pass/fail
    # expectation. It must keep all eleven baseline names as positive cases.
    real = [
        json.loads(line)
        for line in pathlib.Path(options.cases).read_text().splitlines()
        if line.strip()
    ]
    expect(len(real) == 11, f"real case file holds 11 cases (got {len(real)})")
    expect(
        {row["name"] for row in real} == BASELINE_NAMES,
        "real case file keeps the baseline case names",
    )
    expect(all(row["positive"] for row in real), "every baseline case is positive")
    expect(
        len({row["source"] for row in real}) == 11,
        "baseline cases have distinct sources",
    )

    work = pathlib.Path(options.work or tempfile.mkdtemp(prefix="jsc-parity-selftest-"))
    work.mkdir(parents=True, exist_ok=True)
    try:
        # Synthetic all-green input: mechanics only, no engine parity claim.
        synthetic = work / "synthetic.jsonl"
        synthetic.write_text(
            "".join(
                json.dumps(
                    {
                        "name": f"synthetic_{index}",
                        "args": ["-e", f"print({index})"],
                        "source": f"print({index})",
                        "positive": True,
                    }
                )
                + "\n"
                for index in range(11)
            )
        )
        options.cases = str(synthetic)
        case_lines = synthetic.read_text().splitlines()

        expected = work / "expected.jsonl"
        capture = run_gate(
            [
                "--cases",
                options.cases,
                "--native",
                shell,
                "--native-binary",
                shell,
                "--candidate",
                shell,
                "--no-pin",
                "--summary",
                str(work / "summary.json"),
            ]
        )
        expect(
            capture.returncode == 0,
            f"identity replay is green (exit {capture.returncode}): "
            f"{capture.stderr.strip().splitlines()[-1:] }",
        )
        expected.write_text(capture.stdout)
        rows = [
            json.loads(line)
            for line in expected.read_text().splitlines()
            if line.strip()
        ]
        expect(len(rows) == 11, f"identity replay recorded 11 cases (got {len(rows)})")
        expect(all(row["ok"] for row in rows), "every identity case is green")
        summary = json.loads((work / "summary.json").read_text())
        expect(summary["normalization"] == "identity-v1", "normalization is versioned")
        expect(
            summary["same_reference_and_candidate_binary"] is True,
            "identity replay is marked as the same binary",
        )

        # Corrupt one expected stdout and require a red result.
        corrupted = work / "corrupted.jsonl"
        lines = expected.read_text().splitlines()
        mutated = False
        output = []
        for line in lines:
            row = json.loads(line)
            if not mutated:
                row["ref"][1] = row["ref"][1] + "00"
                mutated = True
            output.append(json.dumps(row))
        expect(mutated, "corruption target exists")
        corrupted.write_text("\n".join(output) + "\n")
        replay = run_gate(
            [
                "--cases",
                options.cases,
                "--native",
                shell,
                "--native-binary",
                shell,
                "--candidate",
                shell,
                "--no-pin",
                "--expected",
                str(corrupted),
            ]
        )
        expect(replay.returncode == 1, f"corrupted expectation fails (exit {replay.returncode})")
        expect("RED synthetic_0" in replay.stderr, "corrupted case is reported by name")
        replay_rows = [
            json.loads(line) for line in replay.stdout.splitlines() if line.strip()
        ]
        expect(
            [row for row in replay_rows if not row["ok"]][0]["case"] == "synthetic_0",
            "only the corrupted case is red",
        )

        # Zero cases must be a hard error, not a pass.
        empty = work / "empty.jsonl"
        empty.write_text("")
        zero = run_gate(
            [
                "--cases",
                str(empty),
                "--native",
                shell,
                "--native-binary",
                shell,
                "--candidate",
                shell,
                "--no-pin",
            ]
        )
        expect(zero.returncode == 2, f"zero cases exits 2 (got {zero.returncode})")
        expect("zero cases" in zero.stderr, "zero cases is named in the error")

        # A truncated set must not silently drop baseline cases.
        short = work / "short.jsonl"
        short.write_text("\n".join(case_lines[:10]) + "\n")
        truncated = run_gate(
            [
                "--cases",
                str(short),
                "--native",
                shell,
                "--native-binary",
                shell,
                "--candidate",
                shell,
                "--no-pin",
            ]
        )
        expect(truncated.returncode == 2, "ten cases exit 2")
        expect("at least 11" in truncated.stderr, "short set is rejected explicitly: " + truncated.stderr.strip())

        # Duplicate names must not let one case stand in for another.
        duplicate = work / "duplicate.jsonl"
        duplicate.write_text("\n".join(case_lines + [case_lines[0]]) + "\n")
        copy = run_gate(
            [
                "--cases",
                str(duplicate),
                "--native",
                shell,
                "--native-binary",
                shell,
                "--candidate",
                shell,
                "--no-pin",
            ]
        )
        expect(copy.returncode == 2, "duplicate cases exit 2")
        expect("duplicate" in copy.stderr, "duplicate names are rejected")

        # Missing reference or candidate is red, not skipped.
        missing = run_gate(
            [
                "--cases",
                options.cases,
                "--native",
                str(work / "does-not-exist"),
                "--candidate",
                shell,
                "--no-pin",
            ]
        )
        expect(missing.returncode == 1, "missing reference is red")

        # Missing expectation rows are a hard error.
        partial_expected = work / "partial-expected.jsonl"
        partial_expected.write_text("\n".join(lines[:10]) + "\n")
        partial = run_gate(
            [
                "--cases",
                options.cases,
                "--native",
                shell,
                "--native-binary",
                shell,
                "--candidate",
                shell,
                "--no-pin",
                "--expected",
                str(partial_expected),
            ]
        )
        expect(partial.returncode == 2, "missing expectation rows exit 2")
        expect("missing cases" in partial.stderr, "missing expected cases are named")

        # A recorded source that differs from the executed -e argument must be
        # unusable input, not a green case for the wrong program.
        mismatched = work / "mismatched-source.jsonl"
        rows = [json.loads(line) for line in synthetic.read_text().splitlines() if line.strip()]
        rows[0]["source"] = "print(999)"
        mismatched.write_text(
            "\n".join(json.dumps(row) for row in rows) + "\n"
        )
        source_check = run_gate(
            [
                "--cases",
                str(mismatched),
                "--native",
                shell,
                "--candidate",
                shell,
                "--no-pin",
            ]
        )
        expect(source_check.returncode == 2, "source/argv disagreement exits 2")
        expect(
            "source does not match" in source_check.stderr,
            "source/argv disagreement is named",
        )

        # A candidate library outside the shell's profile directory is
        # unusable input, even when it exists.
        foreign = work / "libjsc_rs.so"
        foreign.write_bytes(b"not the engine")
        foreign_check = run_gate(
            [
                "--cases",
                options.cases,
                "--native",
                shell,
                "--candidate",
                shell,
                "--candidate-binary",
                shell,
                "--candidate-library",
                str(foreign),
                "--no-pin",
            ]
        )
        expect(foreign_check.returncode == 2, "foreign library exits 2")
        expect(
            "different profiles" in foreign_check.stderr,
            "foreign library is named",
        )

        # When the build carries every tier feature, the matrix records 55
        # pairs and a replay missing one mode row is unusable input.
        probe = all(
            subprocess.run(
                [shell, flag, "-e", "print(1)"],
                capture_output=True,
                timeout=60,
            ).returncode
            == 0
            for flag in ("--baseline-jit", "--dfg-tier", "--ftl-jit", "--auto-jit")
        )
        if probe:
            matrix = run_gate(
                [
                    "--cases",
                    options.cases,
                    "--native",
                    shell,
                    "--candidate",
                    shell,
                    "--no-pin",
                    "--modes",
                    "matrix",
                ]
            )
            expect(matrix.returncode == 0, "matrix replay is green")
            matrix_rows = [
                line
                for line in matrix.stdout.splitlines()
                if line.strip()
            ]
            expect(len(matrix_rows) == 55, "matrix records 55 pairs")
            truncated_matrix = work / "matrix-truncated.jsonl"
            truncated_matrix.write_text("\n".join(matrix_rows[:54]) + "\n")
            matrix_replay = run_gate(
                [
                    "--cases",
                    options.cases,
                    "--native",
                    shell,
                    "--candidate",
                    shell,
                    "--no-pin",
                    "--modes",
                    "matrix",
                    "--expected",
                    str(truncated_matrix),
                ]
            )
            expect(matrix_replay.returncode == 2, "truncated matrix replay exits 2")
            expect(
                "missing cases" in matrix_replay.stderr,
                "truncated matrix replay names the missing mode row",
            )
    finally:
        if not options.work:
            shutil.rmtree(work, ignore_errors=True)

    print("selftest: all gate invariants hold")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
