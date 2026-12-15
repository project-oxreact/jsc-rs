# Parity gate

See the [WebAssembly review](results/port4/wasm-review.md) for opcode coverage,
performance measurements and known limitations. The [integration results at
`2b85fef3`](results/port4/README.md) include C clients and shell comparisons.
The [full Test262 comparison at `65c52396`](results/port3/README.md) has
broader coverage on an earlier revision. See the [completion plan](port3/PLAN.md)
and [offline runner](port3/README.md) for the acceptance criteria and commands.

Earlier records include the [initial feature matrix](STATUS.md) and
[paired diagnostics at `3d05717d`](results/parity2/README.md).

`tools/parity/` is the behaviour ledger for the port. It records the pinned
native reference, replays the same eleven cases through the interpreter,
Baseline, DFG, FTL and automatic tier selectors (55 pairs), and keeps the
failures visible. It also audits one build profile, runs thirteen paired C
clients, checks package exports and the locked rebuild, and provides a
versioned suite harness for owners 02–10.

Nothing here is a completion percentage. A green pair means the reference and
the candidate produced identical exit status, stdout and stderr for that exact
input in the recorded environment. Untested families are still untested.

## Files

| Path | Purpose |
| --- | --- |
| `cases.jsonl` | The eleven gate cases. Every case is positive: the pinned native shell exits 0. |
| `expected.jsonl` | The 55 recorded reference rows, one per case and tier mode. |
| `webkit-pin.json` | WebKit revision, native shell and library hashes, case set, locale, normalization version. |
| `bounded.sh` | `timeout` plus `prlimit` bounds used by both wrappers. |
| `native-jsc.sh` | `NATIVE_JSC` wrapper around `$NATIVE_JSC_BIN`. |
| `rust-shell.sh` | `RUST_SHELL` wrapper: first argument is the candidate executable. |
| `profile.py` | Resolves one profile, hashes the shell and library, checks the pin and records CPU, flags and ICU. |
| `gate.py` | Runs reference and candidate, normalizes, compares and prints JSONL. Version 2 adds the five-mode matrix. |
| `capture.sh` | Audits the profile, builds both C probes, runs the 55-pair gate, the 13 clients, and writes raw `evidence/` and portable `results/`. |
| `clients.sh` | Compiles and runs the thirteen C clients against one audited profile library. |
| `run-gate.sh` | Single, matrix or recorded replay through the audited profile. Reusable by owners 02–10. |
| `harness.py` | Versioned suite runner and ignored-test prerequisite partition. |
| `suites.json` | Suite catalogue used by `harness.py`. |
| `report.py` | Coverage and regression report; every row is classified. |
| `exports.py` | Compares public umbrella names with candidate dynamic symbols. |
| `repro.py` | Locked, dependency-free rebuild leaves both artifacts unchanged. |
| `speed_gate.py` | Paired per-kernel speed gate with bootstrap bounds. |
| `seed_slowdown.py` | Publishes the seeded-slowdown negative control. |
| `feature_matrix.sh` | Compiles and optionally tests the default and feature sets at one revision. |
| `selftest.py` | Proves zero cases, truncated sets, duplicates and corrupted expectations fail. |
| `probes/live.c` | Same-context persistence probe, compiled once per library. |
| `results/` | Portable captured results, committed: pairs, live outputs, Proxy rows, summary, red list, feature matrix and speed control. |
| `evidence/` | Raw local ledger and environment with absolute paths; git-ignored. |

## Quick start

```sh
export WEBKIT_RELEASE=/path/to/native-release   # required
export WEBKIT_SOURCE=/path/to/WebKit            # required
# NATIVE_JSC_BIN defaults to $WEBKIT_RELEASE/bin/jsc
export CARGO_TARGET_DIR=/tmp/jsc-parity
export PARITY_PROFILE=release                   # or debug; release is the default
cargo build --locked --all-features
tools/parity/capture.sh            # 55 pairs + 13 clients; nonzero on any difference
```

One profile directory is resolved for the whole run. `capture.sh` and
`clients.sh` hash `$CARGO_TARGET_DIR/$PARITY_PROFILE/jsc` and
`libjsc_rs.so`, require them to share a directory, verify the loader resolves
that exact library, and check the native shell and library against
`webkit-pin.json`. A release shell with a stale debug library is unusable
input, not a result. The matrix needs `--all-features`; capture fails before
running if the candidate rejects `--auto-jit`. Capture also requires a clean
tracked tree, so commit code first and then commit the refreshed results.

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
- A case whose inline source does not equal its `-e` argument.
- A non-positive or non-integer per-case timeout.
- A positive case whose reference exits nonzero, times out or is missing.
- A replay expectation file with a missing case/mode pair, an empty body, duplicates or extra rows.
- A candidate shell and library from different profile directories.
- A missing or foreign candidate library.
- A native shell or library whose SHA-256 or WebKit revision differs from the pin.
- A newly added or renamed case set without updating `webkit-pin.json`.

Timeouts, crashes, missing binaries and stubs are red. No case is skipped and
no failure is waived. `--allow-red` exists for interactive inspection only and
must not be used in CI.

## Modes and the 55 pairs

`--modes single` runs each case once with `--no-jit`. `--modes matrix`
runs the same source five times with `--no-jit`, `--baseline-jit`, `--dfg-tier`,
`--ftl-jit` and `--auto-jit`. The reference is recorded once per case without
candidate tier flags, because a flag alone proves no tier entry. Every mode is
compared byte for byte against that reference. Eleven cases times five modes is
55 pairs.

## Normalization

`identity-v1` rewrites nothing: status, stdout and stderr must match byte for
byte. The identifier and its rule live in `webkit-pin.json` and in every
ledger record. Any future normalization needs a new version, a written rule and
a re-recorded baseline; silently editing expected bytes is not allowed.

## Recorded replay

`expected.jsonl` holds the 55 reference rows captured from the pinned native
shell. Replay without a live reference:

```sh
PARITY_PROFILE=release tools/parity/run-gate.sh replay
```

The replay rejects a missing `(case, mode)` row, a duplicate, an unknown mode
or an extra row.

## Harness for owners 02–10

```sh
python3 tools/parity/harness.py --list
python3 tools/parity/harness.py --run gate-matrix --report evidence/harness.jsonl
python3 tools/parity/harness.py --partition tests --json evidence/ignored.json
python3 tools/parity/harness.py --partition tests --counts-only
```

A suite is `pass`, `fail` or `unavailable` with a named prerequisite. The
partition classifies every ignored test by the prerequisites recorded in its
`#[ignore = "..."]` reason (`NATIVE_JSC`, `WEBKIT_RELEASE`, `WEBKIT_SOURCE`,
`RUST_SHELL`, `OXREACT_SOURCE`, `Node`, `KIT`, `timeout`, `timing`,
`release`, `measurement`). An empty reason is reported as `unstated`.

## Exports, rebuild and feature matrix

```sh
python3 tools/parity/exports.py --output tools/parity/results/public-exports.tsv
python3 tools/parity/repro.py --profile release
tools/parity/feature_matrix.sh --check
tools/parity/feature_matrix.sh --test
```

`exports.py` fails when a public umbrella name is missing from the candidate
library. `repro.py` verifies a dependency-free lock and an offline locked
rebuild that leaves both artifact hashes unchanged. `feature_matrix.sh` records
the revision before and after every feature set and fails if the tree moves.

## Speed gate

```sh
python3 tools/parity/speed_gate.py evidence/perf --mode auto --raw
python3 tools/parity/seed_slowdown.py --out evidence/speed-control
```

`speed_gate.py` prints paired medians, 95% bootstrap bounds and a status per
kernel, and exits nonzero on a slow or inconclusive kernel. It refuses a wrong
case set, one executable used twice, duplicate or missing rounds, empty output,
mismatched stdout or non-positive timings. `seed_slowdown.py` publishes the
negative control used to prove the gate turns red; see
`results/speed-negative-control.tsv`.

## Baseline

The first capture at commit `3821262d` recorded four matches out of eleven
cases (`key_reads`, `wasm_empty`, `hot`, `proxy`). The current capture keeps
the same eleven cases, adds the four tier modes and records 55 pairs. Use
`git show 3821262d:tools/parity/results/pairs.jsonl` to retrieve the original
comparison.

## C and JS reference isolation

`capture.sh` compiles `probes/live.c` twice: once against
`libJavaScriptCore.so` from `WEBKIT_RELEASE`, once against the candidate
`libjsc_rs.so`. Each binary runs in its own process with its own
`LD_LIBRARY_PATH`, and capture verifies that the candidate probe resolved the
audited profile library. The JS gate likewise runs the native wrapper and the
candidate as separate processes. No reference and candidate code share an
address space.

## Replay the Test262 sample

With Python 3.11 or later, use the original screen from the unzipped finish map.
The pinned WebKit Git object store must contain the scripts and harness files.
A sparse checkout works if those blobs have already been fetched.

```sh
python3 tools/parity/replay262.py "$KIT/evidence/test262-screen.tsv" \
    "$CARGO_TARGET_DIR/release/jsc" "$NATIVE_JSC" > /tmp/test262-replay.tsv
```

This compares process exits on the same 2,048 scripts, using the map's
strictness selection and four-second timeout. The report includes the
prior Rust exit, native exit, current Rust exit and diagnostics. Exit 124
marks a timeout. A clean exit does not establish full Test262 conformance.
The script checks the harness and the input file before running any cases.
The suite catalogue exposes the same run as `test262-replay`.
