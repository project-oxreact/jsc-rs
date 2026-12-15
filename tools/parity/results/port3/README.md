# Linux JSC checkpoint at `65c52396`

See the [later integration results](../port4/README.md) for the updated
performance measurements and remaining tasks. The full Test262 results
below apply to this earlier revision.

The all-feature Rust release at `65c52396217ed956383cd2f8f8c839d831068c1c` gained **3,976 paired Test262 passes with zero lost passes** against Rust `49ab9317`. The reference is JSCOnly at WebKit `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`, Linux x86-64, UTC, C.UTF-8. Both speed gates failed at this revision. The [completion plan](../../port3/PLAN.md) and [dependency queue](../../port3/work.tsv) record the plan at that point.

## Test262

The [offline runner](../../port3/README.md) enumerated the pinned import `ebf6ae620a0f292b4845cd4099cb9096735e64ae`. It selected 53,801 non-fixture JavaScript files. Each run used a fresh shell per engine per mode with the default instruction budget. The 8,010 Intl and built-in Temporal paths used six workers and a seven-second wall limit. The other 45,791 paths used ten workers and five seconds. Each partition used batches of at most 550 paths. Metadata determines which modes apply. Neither set excluded features.

| Outcome | Prior | Current |
| --- | ---: | ---: |
| Both meet the expected outcome | 90,352 | 94,328 |
| Native meets it, Rust fails | 9,907 | 5,931 |
| Native meets it, Rust reports unsupported | 755 | 755 |
| Both fail | 1,407 | 1,407 |
| Rust meets it, native disagrees | 69 | 69 |
| Runner cannot execute the variant | 868 | 868 |
| Timeout | 2 | 2 |
| Total | 103,360 | 103,360 |

Use the [family table](test262.tsv) or decompress the [per-variant ledger](test262.tsv.gz) for paths, source blob IDs, modes, expectations and observed status, phase and exit on both runs. The two timeouts were native runs of the deep weak-map staging test. The runner left 842 module variants and 26 raw negatives unexecuted. Module loading, async host behavior, error phase detection and the metadata parser still need qualification. A paired pass means both shells satisfied this runner's checks. This is a diagnostic comparison, not Test262 certification.

| Family | Prior | Current | Variants |
| --- | ---: | ---: | ---: |
| Intl.DisplayNames | 8 | 114 | 114 |
| Intl.DurationFormat | 0 | 220 | 220 |
| Intl.PluralRules | 4 | 106 | 106 |
| Intl.Segmenter | 4 | 158 | 158 |
| Temporal.PlainDateTime | 14 | 1,488 | 1,552 |
| Temporal.ZonedDateTime | 16 | 1,012 | 1,804 |
| Intl Temporal | 116 | 708 | 4,080 |
| Built-in RegExp | 2,480 | 2,480 | 3,756 |

The separate [frozen diagnostic screen](screen.jsonl) went from 3,479 to **3,748 of 4,008** with no losses. The `prior` column of that file is the older kit baseline. The [previous results](../parity2/screen.jsonl) supply the 3,479 comparison. These scripts overlap the full import. Six [budget failures](budget.txt) completed at 100 million instructions in a diagnostic replay. The default remains 10 million.

The first combined build lost six month-day variants and four Atomics variants. Gregorian input range checks now precede substitution of the reference year. Shell workers use bounded backoff when repeatedly loading the same unchanged shared value. Both revisions passed the ten affected variants three times in the final isolated replay. This does not rule out all scheduling variability.

## Rust, ABI and host checks

- Formatting and Clippy with warnings denied passed for the default and all-feature library and binaries. Default library plus 21 selected integration targets passed 2,342 tests with 118 ignored. The all-feature run passed 2,456 library tests with 129 ignored, and 236 integration tests in 55 selected targets including their ignored tests.
- Separate runs exercised 116 of the ignored library checks. Both Apple assembler checks passed. Of 114 differential checks, 108 passed initially. The full Unicode case-mapping run passed after removing the native wrapper's 2 GiB data limit while retaining time and process-group memory bounds. Five WebAssembly comparisons still failed on both the original and current Rust trees. See [the comparison](differentials.tsv). Thirteen timing-only library tests were outside this run.
- The [55 pairs](pairs.jsonl) across five tier selectors and [13 C clients](clients-summary.json) matched. Tier selectors alone cannot prove native tier entry. [Artifact hashes](summary.json), [ABI](abi.tsv), [layout](layout.tsv), [exports](exports.tsv) and the independent [native](bridge-reference.txt) and [Rust](bridge-candidate.txt) bridge outputs are recorded.
- [Oh My Rust](audit.json) reported 1,257 errors and 1,050 warnings, down from 1,262 and 1,051 with no waivers. Its [gate receipt](audit-receipt.json) remains red at static analysis. There are 59 clone-density flags. At least 254 unwrap findings come from three test-only object differential modules. Triage findings individually. The audit does not verify unsafe code.

## Performance

These are loaded-host diagnostics from one session. The [30 randomized fresh-process rounds](perf/runs.jsonl) had matching outputs. The [automatic policy](perf/auto.tsv) missed its preliminary time gate on allocation (3.22× native), JSON (1.16×) and RegExp (1.11×). The [interpreter](perf/rust.tsv) missed seven cases, with RegExp inconclusive. The [retained Application](perf/application/warm.tsv) was 5.63× native on callback and 102× on arithmetic. See [warm C](perf/warm.tsv), [retained scalar](perf/retained/warm.tsv) and [tier counters](perf/tiers.jsonl). No release-speed claim follows from the short cases.

| WebKit microbenchmark, median milliseconds | Previous Rust auto | Rust auto | C++ JSC |
| --- | ---: | ---: | ---: |
| Polymorphic indexed structure | 1,574.29 | 608.88 | 12.65 |
| JSON leaf object | 406.07 | 322.23 | 19.05 |
| Direct call with arity mismatch | 26.26 | 27.16 | 37.65 |

Seven measured repeats per case, excluding warm-up, are in the [current](perf/raw-repeat.jsonl) and [prior](../parity2/perf/raw-repeat.jsonl) records. Separate Fast Anything whole-command scans of the JSON case took 397.9 ms before, 329.7 ms after and 17.9 ms for JSCOnly over seven runs each. The scans did not attribute time to functions. Independent 1 ms CPU sampling over eight executions per case produced [before](perf/cpu-before.txt) and [after](perf/cpu-after.txt) symbol counts. Hashing, descriptor validation and object construction still appear in JSON. Frame resumption and string table setup dominate many indexed-access samples. Unresolved samples include external calls and generated code.

One intermediate regression came from scanning empty protection slots after every high-index release. Moving compaction to collection preserved immediate release of the root. At a gap of 4,096 slots the [median pair cost](probes/calls/gap.tsv) was 48 ns originally, 1,841 ns in the intermediate build and 13 ns after the fix. The [argument-count probes](probes/calls/results.txt) show one fewer allocation request for 0–3 arguments. In [eleven process triples](perf/pairs.jsonl), median paired time improved by 7.5% for a callback and 6.1% for a closure. The arithmetic control changed by less than 1%.

## Remaining cases

- Locale data is bounded. The [extra duration matrix](probes/duration.js) has [47 differing rows](probes/duration.jsonl) in 956, including Persian signs and locale fallback. The [names and plural examples](probes/names-plurals.js) expose [additional differences](probes/names-plurals.jsonl). Segmenter and non-UTC IANA transition behavior require the system ICU build.
- The [mixed typed-array fixture](probes/poly_typed_and_array.js) has matching output but [1,801 invalidations](probes/poly_typed_and_array.baseline). The [allocation fixture](probes/poly_alloc.baseline) records 128 slow exits. Compare [reused input](probes/mono_reused.baseline) and the separate automatic-tier records before changing tier policy.
- Keep the remaining calendars, zone conversions, Temporal.Now, RegExp Unicode workloads, module harness, Wasm validation, cross-platform clients, unsafe verification, memory and latency qualification open. Consult the dependency queue before starting overlapping work.
