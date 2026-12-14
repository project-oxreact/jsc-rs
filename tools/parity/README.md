# Parity gate

See the [Linux checkpoint](STATUS.md) for measured coverage and remaining gaps.

`tools/parity/` is the behaviour ledger for the port. It records the pinned
native reference, replays the same eleven cases against the Rust candidate in
separate processes, and keeps the failures visible.

Nothing here is a completion percentage. A green case means the reference and
the candidate produced identical exit status, stdout and stderr for that exact
input in the recorded environment. Untested families are still untested.

## Files

| Path | Purpose |
| --- | --- |
| `cases.jsonl` | The eleven gate cases. Every case is positive: the pinned native shell exits 0. |
| `webkit-pin.json` | WebKit revision, native binary hash, case set, locale, normalization version. |
| `bounded.sh` | `timeout` plus `prlimit` bounds used by both wrappers. |
| `native-jsc.sh` | `NATIVE_JSC` wrapper around `$NATIVE_JSC_BIN`. |
| `rust-shell.sh` | `RUST_SHELL` wrapper: first argument is the candidate executable. |
| `gate.py` | Runs reference and candidate, normalizes, compares and prints JSONL. |
| `capture.sh` | Builds the C probes, runs the gate, writes raw `evidence/` and portable `results/`. |
| `selftest.py` | Proves zero cases, truncated sets, duplicates and corrupted expectations fail. |
| `probes/live.c` | Same-context persistence probe, compiled once per library. |
| `results/` | Portable captured results, committed: pairs, live outputs, Proxy rows, summary and red list. |
| `evidence/` | Raw local ledger and environment with absolute paths; git-ignored. |

## Quick start

```sh
export WEBKIT_RELEASE=/path/to/native-release   # required
export WEBKIT_SOURCE=/path/to/WebKit            # required
# NATIVE_JSC_BIN defaults to $WEBKIT_RELEASE/bin/jsc
export CARGO_TARGET_DIR=/tmp/jsc-parity
cargo build --locked --all-features
tools/parity/clients.sh            # compares 13 C clients
tools/parity/capture.sh            # exits nonzero on JS or C differences
```

`capture.sh` writes raw evidence (absolute paths, local environment) to
`tools/parity/evidence/`, which is git-ignored, and portable results to
`tools/parity/results/`, which are committed. A different native build changes
the binary hash and requires a new pin and baseline.

For individual tests:

```sh
export WEBKIT_RELEASE=/path/to/native-release
export NATIVE_JSC=$PWD/tools/parity/native-jsc.sh
export RUST_SHELL=$PWD/tools/parity/rust-shell.sh
cargo test --locked --all-features --test check_module_syntax -- --include-ignored
```

`RUST_SHELL` is invoked as `$RUST_SHELL <candidate> <args...>`, matching
`tests/ftl_cli.rs` and `tests/dfg_tier.rs`. `NATIVE_JSC` receives the script
arguments directly, matching `tests/check_module_syntax.rs` and
`tests/ftl/double_cli.rs`.

## What the gate refuses

- An empty case file, a file with fewer than eleven cases, or duplicate names.
- A positive case whose reference exits nonzero, times out or is missing.
- A replay expectation file with a missing case, an empty body or duplicates.
- A native binary whose SHA-256 or WebKit revision differs from the pin.
- A newly added or renamed case set without updating `webkit-pin.json`.

Timeouts, crashes, missing binaries and stubs are red. No case is skipped and
no failure is waived. `--allow-red` exists for interactive inspection only and
must not be used in CI.

## Normalization

`identity-v1` rewrites nothing: status, stdout and stderr must match byte for
byte. The identifier and its rule live in `webkit-pin.json` and in every
ledger record. Any future normalization needs a new version, a written rule and
a re-recorded baseline; silently editing expected bytes is not allowed.

## Baseline

The first capture at commit `3821262d` recorded four matches out of eleven
cases (`key_reads`, `wasm_empty`, `hot`, `proxy`). The current capture keeps the
same cases and the same JSONL fields. Use `git show 3821262d:tools/parity/results/pairs.jsonl`
to retrieve the original comparison.

## C and JS reference isolation

`capture.sh` compiles `probes/live.c` twice: once against
`libJavaScriptCore.so` from `WEBKIT_RELEASE`, once against the candidate
`libjsc_rs.so`. Each binary runs in its own process with its own
`LD_LIBRARY_PATH`. The JS gate likewise runs the native wrapper and the
candidate as separate processes. No reference and candidate code share an
address space.

## Replay the Test262 sample

With Python 3.11 or later, use the original screen from the unzipped finish map.
The pinned WebKit Git object store must contain the scripts and harness files.
A sparse checkout works if those blobs have already been fetched.

```sh
python3 tools/parity/replay262.py "$KIT/evidence/test262-screen.tsv" \
    "$CARGO_TARGET_DIR/debug/jsc" "$NATIVE_JSC" > /tmp/test262-replay.tsv
```

This compares process exits on the same 2,048 scripts, using the map's
strictness selection and four-second timeout. The report includes the
prior Rust exit, native exit, current Rust exit and diagnostics. Exit 124
marks a timeout. A clean exit does not establish full Test262 conformance.
The script checks the harness and the input file before running any cases.
