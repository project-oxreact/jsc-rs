# Integrated Linux parity results

This checkpoint compares the Rust release at `3d05717d4c2151fdbae6533547dcb27dc4f8a596`
with JSCOnly at WebKit `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b` on Linux
x86-64. Both ran in UTC with C.UTF-8. The baseline was `c805558e`. The
[summary](summary.json) identifies both shells, libraries and the ICU data.
The subsequent merge removed a stale comment. The other follow-up changes
cover the replay tools and evidence.

## Diagnostic scripts

| Selection | Baseline clean | New clean | Lost | Still open | Pinned JSC clean |
| --- | ---: | ---: | ---: | ---: | ---: |
| Frozen | 1,662 | 125 | 0 | 261 | 2,048 |
| Disjoint holdout | 1,547 | 145 | 0 | 268 | 1,960 |
| Total | 3,209 | 270 | 0 | 529 | 4,008 |

[All exits](screen.jsonl) record a single mode per path. The scripts are
positive synchronous examples that use only sta.js and assert.js. Clean
means exit zero within four seconds. This gives 3,479 clean Rust executions.
It does not establish a pass rate for the complete Test262 suite.

The [799 original failures](backlog.tsv) retain their owner, path, mode,
observed error and next check. Follow-up suggestions are based on the API
and error, and still need confirmation. Of the 529 remaining cases, 444
involve Temporal and 79 involve other Intl services. The last six are
RegExp and URI loops. [Budget replays](budget.txt) keep the original
10-million-instruction result and a separate 100-million diagnostic.

## Implementation and remaining work

The [40 work items](queue.tsv) map each kit ID to a relevant commit, a
repository-relative evidence path and the next check. A referenced commit
can cover only part of an item. Open rows may have diagnostic evidence only.

| Owner | Integrated coverage | Next checks |
| --- | --- | --- |
| 01 | One release profile, loader and source validation, hashes, negative controls, tier entry reporting | Full Test262 modes, JSC stress, SunSpider, JetStream2 and consistent platform CI |
| 02 | Shared live typed storage, overlapping views, reentry, external ownership, Date, RegExp, Error and retained calls | Additional detach and peer lifetime coverage, persistent host costs |
| 03 | Source URL and line propagation, named classes, static members and callbacks | Full class chains, custom global semantics, per-symbol behavior, private and platform clients |
| 04 | Contextual labels, catch bindings, subclass errors, cache framing, ISO partial dates | Full parser and bytecode corpus, non-ISO calendars |
| 05 | Iterator operations, RegExp methods, proxy has, array length and descriptor lifetimes, Symbol and Uint8Array methods | Profile six budget failures and run the complete object and RegExp suites |
| 06 | Locale and zone services, date formatting and ranges, relative time, locale methods | DurationFormat, DisplayNames, Segmenter, PluralRules, calendar coverage and legacy wrappers |
| 07 | Duration, PlainTime, PlainDate and Instant differences, shared partial-date integration | PlainDateTime, ZonedDateTime, Now, transition arithmetic, calendars and locale integration |
| 08 | Resume leases, collection telemetry, promise handling and stress tests | Long-running jobs, module stress, pause tails, debugger and profiler |
| 09 | Wasm SIMD validation and interpreter execution with compiled fallback | Native lane lowering, feature suites, remaining Wasm proposals |
| 10 | Guarded property and index operations, scalar retained calls and fallback accounting | Object and array code generation, deoptimization and full application performance |

The C [reference](bridge-reference.txt) and [candidate](bridge-candidate.txt)
outputs agree byte for byte. C wrote 77, JS observed 77, JS wrote 88, and C
observed 88. The exception carried line 41 and case.js. Named class creation
succeeded. [All 13 clients](clients-summary.json) matched, and the release
exported [118 public names](exports.tsv). The [C ABI](abi.tsv) matched the
kit. [Rust layout](layout.tsv) is recorded separately. The [55 JS pairs](pairs.jsonl)
compare exit, stdout and stderr. Selecting a tier does not prove it ran.

New unsafe code includes C callback and handle conversions, class definitions,
diagnostic entry points and dynamically loaded ICU functions. Sanitizer and
cross-platform qualification remain open.

## Verification

[Per-target counts](tests.tsv) cover the all-features release library and
86 integration targets (the kit’s 60 plus 26 new targets). These runs passed
2,864 tests with zero failures and 261 ignored. The library contributed
2,443 passes and 129 ignored. Five enabled linkage and SIMD checks passed
in a separate run with ignored tests included. These counts overlap.
The default build passed 2,289 library tests and 66 selected integration
tests. Formatting and Clippy with warnings denied passed for both profiles.

The expanded C client matched the native process in UTC, New York and
Kathmandu with ICU and in UTC without ICU. The first release link failed
and five debug comparison tests hit the temporary storage quota. After
clearing build caches the release run succeeded and all 16 tests in the
affected debug target passed on rerun.

## Performance

Both fresh-process speed gates failed. With 30 paired samples per case,
[automatic tiering](perf/auto.tsv) missed the target for allocation (3.61×
native time), JSON (1.21×) and RegExp (1.60×). The [interpreter](perf/rust.tsv)
missed eight of eleven. The kit compares bootstrap intervals to 1.05×.
Timing includes startup. Concurrent builds ran on this machine, so use these
samples for diagnosis only.

The [C host](perf/warm.tsv), [application](perf/application/warm.tsv) and
[opt-in scalar tier](perf/retained/warm.tsv) use separate warm runs.
Arithmetic took about 299 µs per application call and 3.24 µs with the
scalar tier enabled. The latter still took 4.09× native time by paired
median. [Counters](perf/retained.tsv) show the field and array programs
were declined. Leave the scalar tier disabled to use the interpreter.
Raw measurements include [fresh runs](perf/runs.jsonl), [tier output](perf/tiers.jsonl),
[WebKit repeats](perf/raw-repeat.jsonl) and [isolated variants](perf/raw-isolate.jsonl).
The manifest uses a portable WebKit path. Empty TSV fields are preserved in
the JSON records of the WebKit and isolated runs.

## Reproduction

Use a clean checkout, the extracted JSC-Parity kit in `KIT`, the pinned
checkout in `WEBKIT_SOURCE` with the Test262 blobs available, and the
JSCOnly build in `WEBKIT_RELEASE`. Run from the repository root.

```sh
set -eu
export TZ=UTC LC_ALL=C.UTF-8 CARGO_TARGET_DIR="$PWD/target"
export PARITY_PROFILE=release NATIVE_JSC="$PWD/tools/parity/native-jsc.sh"
D=$(mktemp -d)
B="$CARGO_TARGET_DIR/release"
cargo build --locked --release --all-features
EVIDENCE="$D/evidence" PARITY_RESULTS="$D/results" bash tools/parity/capture.sh
python3 tools/parity/replay262.py "$KIT/evidence/test262-screen.tsv" "$B/jsc" "$NATIVE_JSC" \
  --holdout "$KIT/evidence/holdout.tsv" --checkpoint "$KIT/evidence/current262.tsv" >"$D/screen.tsv"
python3 tools/parity/backlog.py "$KIT" "$D/screen.tsv" >"$D/backlog.tsv"
python3 "$KIT/probes/recheck.py" "$B/jsc" >"$D/recheck.jsonl"
for mode in auto rust
do
  python3 "$KIT/probes/speed_gate.py" tools/parity/results/parity2/perf "$mode" || echo "$mode gate failed"
done
```

Use the kit's section 6 commands for the C probes and fresh timing. To
reproduce the opt-in host, build [retained.rs](../../probes/retained.rs)
with the same rustc arguments as app.rs and pass that executable to warm.py.
Set `RETAINED_STATS` to an output file to collect the tier counters.
