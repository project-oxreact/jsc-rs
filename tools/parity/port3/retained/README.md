# Retained calls on Rust Application and native JSC

Run this benchmark explicitly from the repository root. It is independent of
Cargo tests and the port3 replay. Linux needs Python 3.10+, rustc, a C11
compiler named `cc`, an existing `CARGO_TARGET_DIR` and the pinned
`WEBKIT_RELEASE` headers and shared library. The driver checks the library
SHA-256 in [webkit-pin.json](../../webkit-pin.json) before linking.

## Smoke run

```sh
cargo build --offline --locked --lib
python3 -B tools/parity/port3/retained/bench_selftest.py
python3 -B tools/parity/port3/retained/bench.py \
  --out "$CARGO_TARGET_DIR/retained-smoke" \
  --calls 17 --warmups 2 --rounds 3 --pairs 2 --seed 438
```

Use a **new output directory** for each run. The default profile is `debug`.
Use debug results only to check correctness and the measurement procedure.
The benchmark links the existing `$CARGO_TARGET_DIR/<profile>/libjsc_rs.rlib`
and builds both small drivers in a temporary directory under the target.
For paired measurements select an already built optimized library with
`--profile release`. The profile selects optimization level 0 or 3 for both
drivers. Record the library's build revision and features alongside the
manifest. The benchmark leaves the Rust scalar tier at its default setting.

## Workloads

Each host evaluates one identical function and retains it for the lifetime
of a fresh process. Rust invokes a rooted `Handle` through `Context::call`.
Native JSC protects the function with `JSValueProtect` and uses
`JSObjectCallAsFunction`. Each call reads the numeric result before the
next invocation. The Rust result handle drops on every iteration.

- `primitive` computes `1 + a + 10*b + 100*c` in JS, omitting terms beyond
  the selected arity. One argument gives the kit's add-one workload.
- `callback` forwards the same arguments to a synchronous host function.
  The Rust host closure and the JSC C callback compute the same expression
  and count invocations. Each batch must make exactly one callback per call.
  Primitive batches must make zero.

By default both variants run at arities 0 through 3. Select one case with
`--variant callback --arity 3`. Each batch cycles through eight prepared
rows starting at `[1,11,21]` and ending at `[8,18,28]`. Inputs are Rust
`Primitive::Number` values or native `JSValueRef` numbers. Application's
conversion to VM values is part of its call. Python independently computes
the expected sum including partial cycles. At 17 calls the four sums are
17, 90, 2520 and 43820 for either variant.

## Timing and output

`--pairs` sets the number of fresh Rust/native process pairs per case.
`--seed` controls the shuffled order within each pair. `--cpu N` pins both
hosts to an allowed logical CPU. They run sequentially in UTC and C.UTF-8
with inherited `JSC_*` options and `LD_PRELOAD` removed.

Compilation of the drivers, process startup, context setup, script evaluation,
input preparation and `--warmups` full batches precede all measurements.
Each of `--rounds` measured batches uses a monotonic clock around `--calls`
invocations, numeric extraction and checksum accumulation. Each driver
checks the checksum and callback count outside the timer before continuing.
Engine work triggered during a call, including GC or further tier compilation,
remains in that call's time.

- `manifest.json` records settings, CPU affinity, compiler versions,
  artifact hashes, exact JS and expected results.
- `runs.jsonl` records pair order, exit, stdout, stderr and validated
  `timed_ns` batch durations. Raw stdout columns are batch index, elapsed
  nanoseconds (zero for warmup), checksum and host callback count.
- `summary.tsv` gives the median of per-process median batch times divided
  by calls. It appears only after all cases pass. Timeouts, nonzero exits,
  stderr, missing batches and validation failures cause a nonzero exit.
  Use `--timeout` to set the per-process deadline in seconds.

A smoke run does not establish performance parity. Use the sampling and
promotion criteria in [PLAN.md](../PLAN.md) for a full evaluation.

## Three interfaces and an optional previous build

From the repository root, use prebuilt Linux release artifacts and an
allowed CPU. To capture an earlier revision, save its matching
`libjsc_rs.rlib` and `libjsc_rs.so` in one directory before rebuilding.
The script invokes no Cargo commands.

```sh
python3 -B tools/parity/port3/retained/compare_selftest.py
python3 -B tools/parity/port3/retained/compare.py --cpu 2 \
  --before "$CARGO_TARGET_DIR/previous" --out "$CARGO_TARGET_DIR/paired"
```

Omit `--before` to run only Application, the Rust C bridge and pinned JSC.
The same C source drives both shared libraries. The script checks the pin,
verifies each shared library resolution with ldd and keeps a manifest and
raw.jsonl with every exit and both streams. Seven shuffled process groups
run three warmups and eleven measured batches each. The summary uses the
median of process medians and the median of within-group native ratios.
In addition to the two arity sweeps, the four kit cases use the original
sources and counts from probes/warm.py. CPU, RSS and context switches from
wait4 cover the entire process including startup. No timing gate is implied.

The profile and allocation processes run one warmup and one more batch.
Their elapsed fields are diagnostic only. Profile output includes driver
setup through input source preparation, the first evaluation, and result
extraction. Setting `JSCRS_HOST_STATS=1` before realm creation enables
per-realm stderr counters at teardown. They include warmup calls.

- On the C bridge, `reserve_ns` measures script request admission.
  `step_queue_ns` sums queue delays across begins, operators, object jobs,
  calls and resumes. The first job may wait for realm creation. The
  separate `operation_queue_ns` covers boxed operations such as GC.
  `queue_ns`, `import_ns`, `execution_ns` and `completion_ns` cover
  the first step of retained calls only. `direct_lookup_ns` measures
  dispatch through function and receiver lookup. `direct_convert_ns`
  measures argument packing and validation after lookup. Both are subsets
  of `import_ns` on successful small calls. Root hits, primitive imports and
  promotions count top-level operands, including resumed answers. Exports
  include callback arguments and script results. `export_ns` overlaps other
  phases. A resume measures the complete worker step after a host reply.
- Application counts argument conversions, initial execution, host callbacks,
  resumes, throws, result roots and scalar slot reuse. The manual checkpoint
  queueMicrotask intrinsic is internal and does not count as a host callback.
  Neither host changes its tier or budget policy.
- The allocation processes preload the included Linux glibc counter only.
  The reported slope uses the difference between three times and one times
  the batch size divided by the extra calls in both batches. It counts
  malloc, calloc and realloc requests and requested bytes, including runtime
  activity. Allocations in custom allocators may be invisible. Small slopes
  can be noisy. These counters do not measure live or peak heap bytes.
