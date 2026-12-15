# WebAssembly review on Linux x86-64

The [final task ledger](tasks-final.tsv) lists all 40 verified tasks and the
revision reviewed for each. The last task checks enabled Wasm operations, their
error paths and actual tier entry. It does not require every application
to run at the speed of C++ JSC. The [earlier checkpoint](README.md)
describes a different build.

The release measurements below used Rust revision `172001eb` on
December 15, 2026, with all Cargo features, fat LTO and optimization
level 3. The reference was the [pinned JSCOnly build](../../webkit-pin.json)
at `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`. The follow-up at
`3669acc2` restricted an unused helper to builds with the Linux x86-64
JIT and clarified comments. Both default and interpreter-only builds
passed `cargo check`.

## Coverage

| Check | Result |
| --- | --- |
| Four release test targets from the task | 54 passed, including live native comparisons |
| Additional Wasm feature, tier, module and agent checks | 35 passed |
| Combined tests for JIT selection, JS runtime, agents, Atomics and Wasm function tables | 41 passed |
| [Shell comparison](../../gate.py) | 55 matched across five modes |

The [opcode matrix](../../../../tests/parity2_09_matrix.rs) covers
acceptance, rejection, traps and round trips. All 25 programs covering
28 families matched the reference with automatic tiers, forced compilation
and Wasm compilation disabled. Automatic tiering recorded 2,425,591
native block runs and 113 evaluator runs. Both counters stayed at zero
when compilation was disabled. The [large-module tests](../../../../tests/parity2_09_tiers.rs)
distinguish a slot-limit refusal, a neighboring native function and an
evaluator-only function. The [per-program counters](wasm-tiers.tsv) describe blocks. A compiled
function can still call the runtime for individual operations.

The [address tests](../../../../tests/parity2_09_features/addresses.js)
cover memory64, table64, multiple memories, cross-memory copies and
single-word shared accesses. The memory mutex stays held for shared
native accesses. Regions with multiple shared effects, some SIMD, GC,
exception and atomic operations still use runtime paths.

## Compatibility gaps

A rerun of the submitted branch on the same fixtures recorded 1,038 passes.
The reviewed build gained 18 passes and lost none.

The pinned Wasm suite comparison contains [1,543 test rows](wasm-suite.tsv).
The submitted column is the rerun of `9379053d`. The reviewed column
is the result for `172001eb`. Dashes indicate absent subtest counts.
There were 1,056 passes, 154 Rust failures, four differing WPT
results, 12 reference failures and 317 skips. No row reported an
engine-level `Unsupported` error. The runner used native-generated
Wasm bytes for text fixtures and supplied the feature options requested
by the tests. Native failures and skips do not establish agreement.

Of the Rust failures, 82 exhausted an instruction budget and 33 could
not open a fixture under the shell loader limits. Others include missing
shell and VM utilities, memory and call-depth limits, and exception
text. The four differing WPT rows covered direct calls, indirect calls
and 32-bit and 64-bit memory growth. The [feature table](../../../../tests/parity2_09_simd/STAGES.md)
lists the resource limits. The optional JS reflection API uses
`--useWasmJSTypes=true` in both shells.

The affected Test262 selection had 12,429 execution variants.
Of these, 11,477 passed, 887 failed in both engines and
19 failed only in Rust. The runner also recorded
39 reference disagreements, 6 harness limitations
and one missing source. Compared with the submission, 13 Rust failures
became passes and no previously passing variant regressed. The remaining
19 Rust failures involve TypedArray `copyWithin` (six), dynamic import
(two), deferred import (eight) and module evaluation or exports (three).
This selection covers only part of Test262.

Seven pre-existing integration tests also failed. Four concern the
Baseline Math specialization counters. The others cover module globals
shared with eval, optional-chain bytecode and the runString budget.

## Performance

All [35 paired checks](timings-final.tsv) met the existing performance
limit. For each workload, the upper end of the 95% bootstrap interval for
the median Rust-to-C++ time ratio was at most 1.05. The table labels the
automatic shell `auto`, the Rust application `app` and the C API `bridge`.
The shell used 15 fresh process pairs
per case and the retained calls used seven. These are selected workloads.

A separate five-million-iteration Wasm store/load loop used seven
interleaved samples per binary and mode on CPU 2. The baseline was
the revision before task 09-4. All runs returned the same checksum.

| Wasm tiers | Baseline median | Reviewed median |
| --- | ---: | ---: |
| Disabled | 255 ms | 242 ms |
| Automatic | 357 ms | 358 ms |

This loop remains slower with automatic promotion. The measurements
include process startup and do not establish general Wasm throughput.

## Rechecking the opcode matrix

Set `NATIVE_JSC` to the wrapper for the pinned release shell, following the
[testing instructions](../../../../README.md). From the repository
root, run the matrix and tier tests including the native comparisons.

```sh
cargo test --release --locked --all-features \
  --test parity2_09_matrix --test parity2_09_tiers --test parity2_09_features \
  -- --include-ignored
```

To inspect a single Wasm program, run the release shell with
`--wasm-tier-report`. Compare the default output and counters with
`--wasm-tier-all` for forced compilation and `--useBBQJIT=false --useOMGJIT=false`
for the interpreter control.
