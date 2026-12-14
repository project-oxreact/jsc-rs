# Offline Test262 runner and suite driver

`runner.py` runs one or more Test262 paths against the pinned native JSC and
the Rust candidate. It reads sources, harness and includes from the pinned
WebKit Git object store with offline `git cat-file --batch`, derives
strict/sloppy modes, handles includes, raw/async and negative phases, and
reports every non-pass status explicitly.

`suite_driver.py` enumerates the pinned imported tree, excludes fixtures,
partitions the sorted paths into fixed-size shards, and runs `runner.py` once
per shard with a fixed worker count. Shard names and contents are stable.

## Smoke run

```sh
export WEBKIT_SOURCE=/path/to/WebKit
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}"
cargo build --locked --release --all-features
export NATIVE_JSC_BIN=$WEBKIT_RELEASE/bin/jsc
python3 tools/parity/port3/suite_driver.py \
  --native "$NATIVE_JSC_BIN" --rust "$CARGO_TARGET_DIR/release/jsc" --webkit "$WEBKIT_SOURCE" \
  --prefix test/intl402/Segmenter --limit 2 \
  --shard-size 1 --jobs 2 --out-dir /tmp/t262-smoke
```

Outputs:

- `shard-NNNN.tsv` and `shard-NNNN.json` per shard;
- `manifest.json` with the full fingerprint;
- `summary.json` / `summary.tsv` with status, mode and feature counts.

`unsupported`, `excluded`, `missing-blob`, `timeout`, `rust-fail`,
`native-disagreement` and `both-fail` are preserved in the summary. Shard
completion is not a claim that a test passed.

## Resume

`--resume` reuses a completed shard only when all of these match the manifest:
WebKit pin, Test262 revision, runner hash, native hash, Rust hash, selected
path list and options. A changed binary, pin, runner or option list is
unusable input; use a new output directory.

## Options

- `--prefix DIR` repeatable directory filter; default is all `test/**/*.js`.
- `--limit N`, `--shard-size N`, `--jobs N`, `--workers N`.
- `--exclude-feature` / `--exclude-known` pass to the runner for triage.
- `--dry-run` prints the path/shard counts and fingerprint without running.
- `--pin` overrides the pinned revision only for tests.

Run the focused tests with:

```sh
python3 tools/parity/port3/runner_selftest.py
python3 tools/parity/port3/suite_selftest.py
```
