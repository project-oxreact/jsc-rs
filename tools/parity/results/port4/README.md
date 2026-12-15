# Linux x86-64 integration checkpoint

**36 of the 40 original porting tasks were verified** at Rust revision
`2b85fef3168579f3688f19d7f9657fc71a9bf0c6` on December 15, 2026.
The [task ledger](tasks.tsv) records the scope and reviewed revision of
each task. Five tasks carried forward from the initial review share the
baseline revision `655c2924`. All 36 reviewed revisions are ancestors of
this build. Task counts measure progress against the plan. They do not
measure the percentage of JavaScriptCore implemented.

The reference was the [pinned WebKit JSCOnly release](../../webkit-pin.json)
at `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`. The Rust build used the
locked toolchain, all Cargo features and the standard release profile.
The comparison ran with `TZ=UTC` and `LC_ALL=C.UTF-8`.

The [final ledger](tasks-final.tsv) and [WebAssembly review](wasm-review.md)
record the subsequent verification of the four tasks below.

## Remaining work at this checkpoint

| Task | What still needs verification |
| --- | --- |
| 03-3 | Exercise the exported C signatures with behavioral clients. Separate the platform-specific GLib, Cocoa, Swift and private API requirements. Verify headers, library identity and licensing. |
| 03-4 | After 03-3, check positive, negative and lifetime cases for each applicable symbol, source URL and line diagnostics, callback reentry and sanitizer runs. |
| 05-4 | Finish the large RegExp cases within the default 10 million instructions. Account for each routed case and preserve getter order, proxy traps, exceptions, key order and GC behavior. |
| 09-4 | Cover enabled WebAssembly opcode families with accepted, rejected, trapping and round-trip cases. Check actual compiled execution and investigate any unsupported execution paths. |

The [completion plan](../../port3/PLAN.md) also describes release-wide
checks for other platforms, workloads, memory usage and latency.

## Correctness

| Check on this revision | Result |
| --- | --- |
| Selected release tests | 202 passed across 19 test targets, including native comparisons |
| [Behavior matrix](../../cases.jsonl) | 55/55 matches across interpreter, Baseline, DFG, FTL and automatic modes |
| [C clients](../../clients.sh) | 13/13 matched native JSC |
| [Threaded callback test](../../../../tests/parity2_02/retained_threads.c) | Exactly 2,800 callbacks on each engine across six threads, including reentry, collection and throws |
| [Affected Test262 cases](test262.tsv) | 3,842/3,842 variants passed in the interpreter and again with automatic tiering |

The Test262 selection covered 1,927 files, yielding 1,923 sloppy and
1,919 strict variants. It focused on property descriptors, arrays, JSON,
proxies, strings, RegExp, typed arrays and expressions. Both modes ran the
same selection. The [earlier full comparison](../port3/README.md) measured
103,360 variants at `65c52396`. No full-suite count is available for this
integration build.

## Performance

The [per-workload table](timings.tsv) reports Rust time divided by C++ JSC
time. Lower is faster. To pass, a workload had to match the expected
output and effects and have an upper 95% confidence bound at or below
**1.05**. A bound above that limit remains outside the gate even when
the median is faster.

| Path | Cases within limit | Pairs per case | Largest upper bound | Workload |
| --- | ---: | ---: | ---: | --- |
| Rust Application | 12/12 | 34 | 0.7088 | Zero-argument callback |
| C bridge | 12/12 | 34 | 1.0340 | Zero-argument callback |
| Shell with `--auto-jit` | 11/11 | 60 | 0.9613 | Allocation |
| Shell interpreter control | 6/11 | 60 | 4.7583 | Arithmetic |

The first three rows comprise the 35 timing checks. The last row uses
the same all-features executable without a JavaScript tier flag. Arithmetic,
array access, calls, field access and typed arrays exceeded the limit in
that mode. The measurements do not establish the speed of a default
Cargo build or of arbitrary applications.

Four sessions contributed all measured pairs on CPU 2. The
[retained-call comparison](../../port3/retained/README.md#three-interfaces-and-an-optional-previous-build)
used 7, 9, 9 and 9 process pairs per workload. Each process ran three
warm-up batches and eleven measured batches. Each shell session discarded
one warm-up round and measured fifteen fresh process pairs per case.
The reported intervals use 10,000 bootstrap resamples of paired ratios.
The [shell gate](../../speed_gate.py) also detected a synthetic 1.25×
allocation slowdown in a separate negative control.

### What actually ran

The [retained path](../../../../tests/parity2_10_retained.rs) used guarded
integer specialization and forwarded four host callback shapes without
generating machine code for the wrappers. No retained sites were declined.
The automatic shell reported three declines even though all eleven
workloads met the timing limit.

| Workload | Decision |
| --- | --- |
| Allocation | Baseline retired the hot function after repeated slow exits. |
| RegExp | Baseline could not enter the loop through OSR because its liveness analysis did not handle `op_new_reg_exp`. |
| Promise | FTL declined the callback before compilation because its shape was unsupported. |

The [forced-exit tests](../../../../tests/parity2_10_perf_gate.rs) check
that retries preserve checksums, exceptions and observable effects. The
[global-class client](../../../../tests/parity2_03/global_forward.c)
also checks that a warmed host call observes a temporary override and its
removal. The Wasm shell result includes startup and cannot establish
throughput for individual Wasm functions or JS/Wasm calls.

| Instrumented path | Code across workloads | Compilation time | Peak process RSS |
| --- | ---: | ---: | ---: |
| Application | 63,090 bytes mapped | 0.995 ms including specialization | 24,372 KiB |
| C bridge | Not measured separately | Not measured separately | 24,372 KiB |
| Automatic shell | 129,003 bytes generated by Baseline and FTL | 1.288 ms | 15,112 KiB |

Compilation counters came from separate instrumented runs. Peak RSS
is the largest observed process size, including startup. It does not
measure the live JS heap or collection pause times.

## Checking a new build

From the repository root, set up the [native reference and environment](../../README.md)
and choose a fresh target directory. Use the same all-features release
for the shell and library.

```sh
export CARGO_TARGET_DIR="$PWD/target"
export PARITY_PROFILE=release TZ=UTC LC_ALL=C.UTF-8
cargo build --locked --offline --release --all-features --lib --bin jsc
bash tools/parity/run-gate.sh matrix
bash tools/parity/clients.sh
```

The [offline runner](../../port3/README.md) explains how to select and
record Test262 suites. Record the new revision and hashes with the
results. The SHA-256 hashes below identify the binaries used for this
snapshot.

| Rust artifact | SHA-256 |
| --- | --- |
| `jsc` | `88d32ad46a9b6e82f0048f698ec8627d8880abc4234b4dae0f138ed01cc2fd52` |
| `libjsc_rs.so` | `b556159b200538a92d9724a035068419d147d3cf8094c6f50edf83cf20d2a225` |
| `libjsc_rs.rlib` | `a64d837b3b1f1e846d35e3b0efcc05a5d81738bdf80c2bc57648e5ef3661ad15` |
