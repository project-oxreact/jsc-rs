#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Focused tests for the Test262 suite driver.

Uses a temporary Git repository and a fake runner, so it needs neither WebKit
nor an engine build. It covers prefix and fixture filtering, stable sharding,
fingerprint changes, explicit status summaries, and resume rules.
"""

from __future__ import annotations

import json
import os
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
DRIVER = HERE / "suite_driver.py"
sys.path.insert(0, str(HERE))
import suite_driver  # noqa: E402


def check(condition: bool, message: str) -> None:
    if not condition:
        print(f"suite_selftest: FAIL: {message}", file=sys.stderr)
        raise SystemExit(1)


def make_repo(root: pathlib.Path) -> pathlib.Path:
    repo = root / "webkit"
    repo.mkdir()
    files = {
        "test/a/one.js": "one\n",
        "test/a/two.js": "two\n",
        "test/a/three.js": "three\n",
        "test/a/fixtures/four.js": "fixture\n",
        "test/a/five_FIXTURE.js": "fixture\n",
        "test/b/six.js": "six\n",
        "test/status/missing.js": "missing\n",
        "test/status/timeout.js": "timeout\n",
        "test/status/unsupported.js": "unsupported\n",
        "test/status/excluded.js": "excluded\n",
        "test/signals/signal.js": "signal\n",
        "harness/not-a-test.js": "harness\n",
    }
    for relative, text in files.items():
        path = repo / "JSTests" / "test262" / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
    subprocess.run(["git", "config", "user.email", "suite@example.test"], cwd=repo, check=True)
    subprocess.run(["git", "config", "user.name", "suite"], cwd=repo, check=True)
    subprocess.run(["git", "add", "."], cwd=repo, check=True)
    subprocess.run(["git", "commit", "-qm", "fixture"], cwd=repo, check=True)
    return repo


def faux_runner(path: pathlib.Path) -> None:
    path.write_text(
        """#!/usr/bin/env python3
import argparse, json, os, sys
p = argparse.ArgumentParser()
p.add_argument('--paths', nargs='+', required=True)
p.add_argument('--out', required=True)
p.add_argument('--json', required=True)
p.add_argument('--native'); p.add_argument('--rust'); p.add_argument('--webkit')
p.add_argument('--workers'); p.add_argument('--timeout')
args, _ = p.parse_known_args()
log = os.environ.get('FAKE_LOG')
if log:
    with open(log, 'a', encoding='utf-8') as handle:
        for path in args.paths:
            handle.write(path + '\\n')
rows = []
counts = {}
for path in args.paths:
    name = path.rsplit('/', 1)[-1]
    if 'signal' in name:
        os.kill(os.getpid(), 15)
    status = ('missing-blob' if 'missing' in name else
              'timeout' if 'timeout' in name else
              'unsupported' if 'unsupported' in name else
              'excluded' if 'excluded' in name else 'pass')
    counts[status] = counts.get(status, 0) + 1
    rows.append({'path': path, 'mode': 'sloppy', 'features': 'Example',
                 'status': status, 'detail': '', 'native_exit': 0, 'rust_exit': 0,
                 'native_class': '', 'rust_class': '', 'native_phase': '',
                 'rust_phase': '', 'flags': '', 'expected': 'pass'})
with open(args.out, 'w', encoding='utf-8') as handle:
    handle.write('path\\tmode\\tflags\\tfeatures\\texpected\\tstatus\\tnative_exit\\trust_exit\\tnative_class\\trust_class\\tnative_phase\\trust_phase\\tdetail\\n')
    for row in rows:
        handle.write('\\t'.join(str(row[k]) for k in
            ('path','mode','flags','features','expected','status','native_exit','rust_exit',
             'native_class','rust_class','native_phase','rust_phase','detail')) + '\\n')
with open(args.json, 'w', encoding='utf-8') as handle:
    json.dump({'rows': rows, 'status_counts': counts, 'blob_batch_calls': 1}, handle)
sys.exit(0)
""",
        encoding="utf-8",
    )


def run_driver(*args: str, env: dict | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(DRIVER), *args],
        capture_output=True,
        text=True,
        env={**os.environ, **(env or {})},
    )


def test_enumerate_and_shards(repo: pathlib.Path) -> None:
    paths = suite_driver.enumerate_paths(str(repo), "HEAD", [])
    check(
        paths
        == [
            "test/a/one.js",
            "test/a/three.js",
            "test/a/two.js",
            "test/b/six.js",
            "test/signals/signal.js",
            "test/status/excluded.js",
            "test/status/missing.js",
            "test/status/timeout.js",
            "test/status/unsupported.js",
        ],
        "fixture/prefix enumeration",
    )
    filtered = suite_driver.enumerate_paths(str(repo), "HEAD", ["test/a"])
    check(filtered == ["test/a/one.js", "test/a/three.js", "test/a/two.js"], "prefix filter")
    parts = suite_driver.shards(paths, 2)
    check(len(parts) == 5 and parts[0] == paths[:2] and parts[-1] == paths[8:], "stable shards")
    check(suite_driver.shards(paths, 10) == [paths], "single short shard")
    suite_driver.validate_plan(paths, parts)
    try:
        suite_driver.validate_plan(paths + [paths[0]], suite_driver.shards(paths + [paths[0]], 2))
        check(False, "duplicate plan rejected")
    except SystemExit as error:
        check(error.code == 2, "duplicate plan exits 2")


def main() -> int:
    with tempfile.TemporaryDirectory(prefix="suite-selftest-") as tmp:
        root = pathlib.Path(tmp)
        repo = make_repo(root)
        faux = root / "fake_runner.py"
        faux_runner(faux)
        native = root / "native.bin"
        rust = root / "rust.bin"
        native.write_bytes(b"native")
        rust.write_bytes(b"rust")
        out = root / "out"
        log = root / "invocations.log"
        test_enumerate_and_shards(repo)

        base = [
            "--native", str(native), "--rust", str(rust), "--webkit", str(repo),
            "--runner", str(faux), "--pin", "HEAD", "--prefix", "test/a",
            "--shard-size", "2", "--jobs", "2", "--out-dir", str(out),
        ]
        first = run_driver(*base, env={"FAKE_LOG": str(log)})
        check(first.returncode == 0, f"driver run: {first.stderr}")
        check((out / "manifest.json").is_file(), "manifest written")
        check(sorted(p.name for p in out.glob("shard-*.tsv")) == ["shard-0000.tsv", "shard-0001.tsv"], "stable shard names")
        summary = json.loads((out / "summary.json").read_text())
        check(summary["complete"] is True, "complete summary")
        check(summary["status_counts"].get("pass") == 3, "pass count")
        check(summary["mode_counts"].get("sloppy") == 3, "mode count")
        check(summary["feature_counts"].get("Example") == 3, "feature count")

        before = log.read_text().splitlines()
        second = run_driver(*base, "--resume", env={"FAKE_LOG": str(log)})
        check(second.returncode == 0, f"resume: {second.stderr}")
        check(log.read_text().splitlines() == before, "resume reused completed shards")
        check(len(before) == len(set(before)), "no path replayed across shards")

        # Truncate a completed shard: resume must not reuse it.
        truncated = out / "shard-0001.tsv"
        header = truncated.read_text().splitlines()[0] + "\n"
        truncated.write_text(header)
        resumed_again = run_driver(*base, "--resume", env={"FAKE_LOG": str(log)})
        check(resumed_again.returncode == 0, f"truncated resume: {resumed_again.stderr}")
        check(len(log.read_text().splitlines()) > len(before), "truncated shard reruns")

        changed = root / "rust-changed.bin"
        changed.write_bytes(b"rust-changed")
        refused = run_driver(
            *[
                "--native", str(native), "--rust", str(changed), "--webkit", str(repo),
                "--runner", str(faux), "--pin", "HEAD", "--prefix", "test/a",
                "--shard-size", "2", "--jobs", "2", "--out-dir", str(out), "--resume",
            ]
        )
        check(refused.returncode == 2, "changed binary refuses resume")
        check("resume refused" in refused.stderr, "resume refusal names the mismatch")

        status_out = root / "status-out"
        status = run_driver(
            *[
                "--native", str(native), "--rust", str(rust), "--webkit", str(repo),
                "--runner", str(faux), "--pin", "HEAD", "--prefix", "test/status",
                "--shard-size", "4", "--out-dir", str(status_out),
            ]
        )
        check(status.returncode == 0, f"status run: {status.stderr}")
        status_summary = json.loads((status_out / "summary.json").read_text())
        for expected in ("missing-blob", "timeout", "unsupported", "excluded"):
            check(status_summary["status_counts"].get(expected) == 1, f"explicit {expected} count")
        check(status_summary["complete"] is True, "non-pass statuses do not break completion")

        runner_changed = root / "fake_runner_changed.py"
        runner_changed.write_text(faux.read_text() + "\n# changed\n", encoding="utf-8")
        refused_runner = run_driver(
            *[
                "--native", str(native), "--rust", str(rust), "--webkit", str(repo),
                "--runner", str(runner_changed), "--pin", "HEAD", "--prefix", "test/a",
                "--shard-size", "2", "--jobs", "2", "--out-dir", str(out), "--resume",
            ]
        )
        check(refused_runner.returncode == 2, "changed runner refuses resume")

        signal_out = root / "signal-out"
        signal = run_driver(
            *[
                "--native", str(native), "--rust", str(rust), "--webkit", str(repo),
                "--runner", str(faux), "--pin", "HEAD", "--prefix", "test/signals",
                "--shard-size", "1", "--out-dir", str(signal_out),
            ]
        )
        check(signal.returncode == 1, "signal shard is not a pass")
        signal_summary = json.loads((signal_out / "summary.json").read_text())
        check(signal_summary["complete"] is False, "signal summary incomplete")
        check(signal_summary["status_counts"].get("driver:driver-error") == 1, "signal classified")

        dry = run_driver(
            "--native", str(native), "--rust", str(rust), "--webkit", str(repo),
            "--runner", str(faux), "--pin", "HEAD", "--prefix", "test/a", "--dry-run",
        )
        check(dry.returncode == 0 and '"paths": 3' in dry.stdout, "dry run")
    print("suite_selftest: all checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
