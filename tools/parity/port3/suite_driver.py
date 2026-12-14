#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Reusable offline suite driver for the pinned imported Test262 tree.

Enumerates every non-fixture `test/**/*.js` path from the pinned WebKit Git
object store, partitions the sorted list into fixed-size shards, and invokes
`runner.py` once per shard with a fixed worker count. Shard files and the
summary use stable names.

Resume is allowed only when the WebKit pin, runner hash, native binary hash,
Rust binary hash, selected path list and options all match the previous
manifest. A mismatch is unusable input; a completed shard is never reused
under a different binary or runner.

The driver does not decide that a test failed: it preserves every runner
status (`unsupported`, `excluded`, `missing-blob`, `timeout`, `rust-fail`,
`native-disagreement`, `both-fail`, ...) in the summary. Exit status is 0 when
every shard completed, 1 when a shard could not run, 2 for unusable input.

Run a small smoke subset with `--prefix ... --limit N`.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import runner  # noqa: E402

DRIVER_VERSION = "1.0"
TEST262_REVISION = "ebf6ae620a0f292b4845cd4099cb9096735e64ae"


def die(message: str, code: int = 2) -> "NoReturn":
    print(f"suite: {message}", file=sys.stderr)
    raise SystemExit(code)


def sha256_file(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def sha256_text(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()


def normalize_prefix(prefix: str) -> str:
    return prefix.removeprefix("JSTests/test262/").strip("/")


def is_fixture(path: str) -> bool:
    return (
        "/fixtures/" in path
        or path.endswith("_FIXTURE.js")
        or "/__/" in path
        or path.rsplit("/", 1)[-1].startswith("_")
    )


def enumerate_paths(checkout: str, pin: str, prefixes: list[str]) -> list[str]:
    try:
        output = subprocess.check_output(
            [
                "git",
                "--no-lazy-fetch",
                "-C",
                checkout,
                "ls-tree",
                "-r",
                "--name-only",
                pin,
                "JSTests/test262/test",
            ],
            stderr=subprocess.PIPE,
            text=True,
            timeout=120,
            env={
                **os.environ,
                "GIT_NO_LAZY_FETCH": "1",
                "GIT_OPTIONAL_LOCKS": "0",
                "GIT_TERMINAL_PROMPT": "0",
            },
        )
    except (OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        die(f"cannot list pinned Test262 paths: {error}")
    selected = []
    normalized = [normalize_prefix(prefix) for prefix in prefixes]
    for entry in output.splitlines():
        if not entry.endswith(".js"):
            continue
        path = entry.removeprefix("JSTests/test262/")
        if not path.startswith("test/") or is_fixture(path):
            continue
        if normalized and not any(
            path == prefix or path.startswith(prefix + "/") for prefix in normalized
        ):
            continue
        selected.append(path)
    return sorted(set(selected))


def shards(paths: list[str], size: int) -> list[list[str]]:
    return [paths[start : start + size] for start in range(0, len(paths), size)]


def validate_plan(paths: list[str], batches: list[list[str]]) -> None:
    if len(paths) != len(set(paths)):
        die("selected paths contain duplicates")
    seen: set[str] = set()
    for batch in batches:
        if not batch:
            die("empty shard in plan")
        if len(batch) != len(set(batch)):
            die("duplicate path inside a shard")
        if seen & set(batch):
            die("path assigned to more than one shard")
        seen.update(batch)
    if seen != set(paths):
        die("shards do not cover the selected paths exactly")


def read_shard_paths(tsv: pathlib.Path) -> list[str] | None:
    if not tsv.is_file():
        return None
    try:
        import csv

        with open(tsv, encoding="utf-8", newline="") as handle:
            rows = list(csv.DictReader(handle, delimiter="\t"))
    except (OSError, csv.Error):
        return None
    if not rows or "path" not in rows[0]:
        return None
    return [row["path"] for row in rows]


def shard_rows_complete(
    paths: list[str], tsv: pathlib.Path, expected_rows: int | None = None
) -> str | None:
    rows = read_shard_paths(tsv)
    if rows is None:
        return "missing or unreadable shard TSV"
    if not rows:
        return "shard TSV has no data rows"
    if expected_rows is not None and len(rows) != expected_rows:
        return f"shard TSV has {len(rows)} rows, expected {expected_rows}"
    missing = sorted(set(paths) - set(rows))
    if missing:
        return "shard TSV missing paths: " + ", ".join(missing[:3])
    return None


def fingerprint(
    *,
    pin: str,
    runner_path: pathlib.Path,
    native: pathlib.Path,
    rust: pathlib.Path,
    paths: list[str],
    timeout: int,
    workers: int,
    shard_size: int,
    excluded_features: list[str],
) -> dict:
    return {
        "driver_version": DRIVER_VERSION,
        "test262_revision": TEST262_REVISION,
        "pin": pin,
        "runner_sha256": sha256_file(runner_path),
        "native_sha256": sha256_file(native),
        "rust_sha256": sha256_file(rust),
        "paths_sha256": sha256_text("\n".join(paths)),
        "path_count": len(paths),
        "timeout": timeout,
        "workers": workers,
        "shard_size": shard_size,
        "excluded_features": sorted(set(excluded_features)),
    }


def read_json(path: pathlib.Path) -> dict | None:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None


def atomic_json(path: pathlib.Path, record: dict) -> None:
    temporary = path.with_suffix(path.suffix + ".tmp")
    temporary.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    os.replace(temporary, path)


def atomic_text(path: pathlib.Path, text: str) -> None:
    temporary = path.with_suffix(path.suffix + ".tmp")
    temporary.write_text(text, encoding="utf-8")
    os.replace(temporary, path)


def shard_name(index: int, width: int) -> str:
    return f"shard-{index:0{width}d}"


def run_shard(
    *,
    index: int,
    width: int,
    paths: list[str],
    args: argparse.Namespace,
    runner_path: pathlib.Path,
    expected: dict,
    out_dir: pathlib.Path,
) -> dict:
    name = shard_name(index, width)
    tsv = out_dir / f"{name}.tsv"
    json_path = out_dir / f"{name}.json"
    tsv.unlink(missing_ok=True)
    json_path.unlink(missing_ok=True)
    metadata = {
        "kind": "suite-shard",
        "driver_version": DRIVER_VERSION,
        "shard": index,
        "tsv": tsv.name,
        "paths": paths,
        "path_hash": sha256_text("\n".join(paths)),
        "fingerprint": expected,
        "complete": False,
    }
    command = [
        sys.executable,
        str(runner_path),
        "--native",
        str(args.native),
        "--rust",
        str(args.rust),
        "--webkit",
        str(args.webkit),
        "--out",
        str(tsv),
        "--json",
        str(json_path),
        "--workers",
        str(args.workers),
        "--timeout",
        str(args.timeout),
        "--paths",
        *paths,
    ]
    for feature in args.exclude_feature:
        command.extend(["--exclude-feature", feature])
    if args.exclude_known:
        command.append("--exclude-known")
    try:
        process = subprocess.run(
            command,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=max(120, args.timeout * len(paths) + 120),
        )
    except subprocess.TimeoutExpired:
        metadata.update(status="driver-timeout", complete=True)
        atomic_json(out_dir / f"{name}.json", metadata)
        return metadata
    if process.returncode != 0:
        metadata.update(
            status="driver-error",
            exit=process.returncode,
            signal=(-process.returncode) if process.returncode < 0 else None,
            stderr=process.stderr[-2000:],
            complete=True,
        )
        atomic_json(out_dir / f"{name}.json", metadata)
        return metadata
    if not tsv.is_file():
        metadata.update(status="driver-error", detail="runner wrote no TSV", complete=True)
        atomic_json(out_dir / f"{name}.json", metadata)
        return metadata
    report = read_json(json_path)
    if report is None or "rows" not in report:
        metadata.update(status="driver-error", detail="runner wrote no readable JSON", complete=True)
        atomic_json(out_dir / f"{name}.json", metadata)
        return metadata
    row_error = shard_rows_complete(paths, tsv, len(report["rows"]))
    if row_error:
        metadata.update(status="driver-error", detail=row_error, complete=True)
        atomic_json(out_dir / f"{name}.json", metadata)
        return metadata
    metadata.update(
        status="complete",
        exit=0,
        rows=len(report["rows"]),
        status_counts=report.get("status_counts", {}),
        blob_batch_calls=report.get("blob_batch_calls"),
        complete=True,
    )
    atomic_json(out_dir / f"{name}.json", metadata)
    return metadata


def summarize(records: list[dict], out_dir: pathlib.Path) -> dict:
    statuses: dict[str, int] = {}
    modes: dict[str, int] = {}
    features: dict[str, int] = {}
    driver_errors = 0
    rows = 0
    for record in records:
        if record.get("status") != "complete":
            driver_errors += 1
            statuses[f"driver:{record.get('status', 'unknown')}"] = (
                statuses.get(f"driver:{record.get('status', 'unknown')}", 0) + 1
            )
            continue
        rows += record.get("rows", 0)
        for status, count in (record.get("status_counts") or {}).items():
            statuses[status] = statuses.get(status, 0) + count
    # Read shard TSVs only for mode/feature breakdowns; the counts above stay
    # authoritative. This keeps unsupported/missing/timeout explicit even
    # when a shard has no rows for that status.
    for record in records:
        if record.get("status") != "complete":
            continue
        tsv = out_dir / record.get("tsv", "")
        if not tsv.is_file():
            continue
        try:
            import csv

            with open(tsv, encoding="utf-8", newline="") as handle:
                for row in csv.DictReader(handle, delimiter="\t"):
                    modes[row.get("mode", "")] = modes.get(row.get("mode", ""), 0) + 1
                    for feature in (row.get("features") or "").split(","):
                        if feature:
                            features[feature] = features.get(feature, 0) + 1
        except OSError:
            continue
    summary = {
        "kind": "test262-suite",
        "driver_version": DRIVER_VERSION,
        "test262_revision": TEST262_REVISION,
        "shards": len(records),
        "rows": rows,
        "driver_errors": driver_errors,
        "status_counts": dict(sorted(statuses.items())),
        "mode_counts": dict(sorted(modes.items())),
        "feature_counts": dict(sorted(features.items())),
        "complete": driver_errors == 0 and all(r.get("status") == "complete" for r in records),
    }
    atomic_json(out_dir / "summary.json", summary)
    lines = ["status\tcount"]
    for status, count in summary["status_counts"].items():
        lines.append(f"{status}\t{count}")
    atomic_text(out_dir / "summary.tsv", "\n".join(lines) + "\n")
    return summary


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", default=os.environ.get("NATIVE_JSC_BIN", ""))
    parser.add_argument("--rust", default=os.environ.get("PARITY_RUST_SHELL", ""))
    parser.add_argument("--webkit", default=os.environ.get("WEBKIT_SOURCE", ""))
    parser.add_argument("--runner", default=str(HERE / "runner.py"))
    parser.add_argument("--pin", default=runner.PIN)
    parser.add_argument("--prefix", action="append", default=[], metavar="DIR")
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--shard-size", type=int, default=500)
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--workers", type=int, default=1)
    parser.add_argument("--timeout", type=int, default=10)
    parser.add_argument("--out-dir")
    parser.add_argument("--resume", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--exclude-feature", action="append", default=[])
    parser.add_argument("--exclude-known", action="store_true")
    args = parser.parse_args()

    for name, value in (
        ("native", args.native),
        ("rust", args.rust),
        ("runner", args.runner),
    ):
        if not value or not pathlib.Path(value).is_file():
            die(f"--{name} must name an existing file")
    if not args.webkit or not pathlib.Path(args.webkit).is_dir():
        die("--webkit must name an existing WebKit checkout")
    if args.shard_size <= 0 or args.jobs <= 0 or args.workers <= 0:
        die("shard size, jobs and workers must be positive")
    if args.timeout <= 0:
        die("timeout must be positive")
    if os.path.samefile(args.native, args.rust):
        die("native and Rust binaries must be distinct")

    if not args.dry_run and not args.out_dir:
        die("--out-dir is required unless --dry-run")
    native = pathlib.Path(args.native).resolve()
    rust = pathlib.Path(args.rust).resolve()
    webkit = pathlib.Path(args.webkit).resolve()
    runner_path = pathlib.Path(args.runner).resolve()
    out_dir = pathlib.Path(args.out_dir) if args.out_dir else None

    paths = enumerate_paths(str(webkit), args.pin, args.prefix)
    if args.limit:
        paths = paths[: args.limit]
    if not paths:
        die("no non-fixture Test262 paths selected")
    batches = shards(paths, args.shard_size)
    validate_plan(paths, batches)
    width = max(4, len(str(len(batches))))
    expected = fingerprint(
        pin=args.pin,
        runner_path=runner_path,
        native=native,
        rust=rust,
        paths=paths,
        timeout=args.timeout,
        workers=args.workers,
        shard_size=args.shard_size,
        excluded_features=args.exclude_feature + (
            ["builtin-triage-list"] if args.exclude_known else []
        ),
    )
    if args.dry_run:
        print(
            json.dumps(
                {
                    "paths": len(paths),
                    "shards": len(batches),
                    "shard_size": args.shard_size,
                    "fingerprint": expected,
                },
                indent=2,
            )
        )
        return 0

    manifest_path = out_dir / "manifest.json"
    out_dir.mkdir(parents=True, exist_ok=True)
    if manifest_path.exists():
        previous = read_json(manifest_path)
        if previous is None:
            die(f"unreadable manifest: {manifest_path}")
        if previous.get("fingerprint") != expected:
            die(
                "resume refused: pin, runner, binaries, paths or options changed; "
                "use a new output directory"
            )
        if not args.resume:
            die("output directory already has a manifest; pass --resume")
    else:
        if any(out_dir.iterdir()):
            die("output directory is not empty and has no manifest")
        atomic_json(
            manifest_path,
            {
                "kind": "test262-suite-manifest",
                "driver_version": DRIVER_VERSION,
                "fingerprint": expected,
                "shards": len(batches),
                "shard_size": args.shard_size,
                "complete": False,
            },
        )

    records: list[dict] = []
    pending: list[tuple[int, list[str]]] = []
    for index, batch in enumerate(batches):
        name = shard_name(index, width)
        record = read_json(out_dir / f"{name}.json")
        if args.resume and record is not None:
            same = (
                record.get("status") == "complete"
                and record.get("fingerprint") == expected
                and record.get("path_hash") == sha256_text("\n".join(batch))
                and shard_rows_complete(
                    batch, out_dir / f"{name}.tsv", record.get("rows")
                ) is None
            )
            if same:
                records.append(record)
                continue
        pending.append((index, batch))

    def work(item: tuple[int, list[str]]) -> dict:
        return run_shard(
            index=item[0],
            width=width,
            paths=item[1],
            args=args,
            runner_path=runner_path,
            expected=expected,
            out_dir=out_dir,
        )

    if args.jobs == 1:
        for item in pending:
            records.append(work(item))
    else:
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
            records.extend(pool.map(work, pending))
    records.sort(key=lambda record: record.get("shard", 0))
    summary = summarize(records, out_dir)
    atomic_json(
        manifest_path,
        {
            "kind": "test262-suite-manifest",
            "driver_version": DRIVER_VERSION,
            "fingerprint": expected,
            "shards": len(batches),
            "shard_size": args.shard_size,
            "complete": summary["complete"],
            "summary": summary,
        },
    )
    print(
        f"suite: paths={len(paths)} shards={len(batches)} rows={summary['rows']} "
        f"driver_errors={summary['driver_errors']} complete={summary['complete']}",
        file=sys.stderr,
    )
    for status, count in summary["status_counts"].items():
        print(f"suite: {status}={count}", file=sys.stderr)
    return 0 if summary["complete"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
