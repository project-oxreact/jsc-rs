# Historical open rows

See the [integration checkpoint](results/port4/README.md#remaining-work)
for tasks still open at `2b85fef3`. The rows below describe the earlier
[frozen harness results](STATUS.md). Each row
names an owner, a reproducer and the specific remaining dependency. The
frozen Test262 table is `results/test262-open.tsv`; `report.py` classifies
every row and fails on an unclassified one.

## Frozen Test262 sample (387 open)

| family | rows | owner | reproducer | remaining dependency |
| --- | ---: | --- | --- | --- |
| Temporal | 290 | 07 | `python3 tools/parity/replay262.py "$KIT/evidence/test262-screen.tsv" "$CARGO_TARGET_DIR/release/jsc" "$NATIVE_JSC"`, then filter `test/built-ins/Temporal` | PlainDateTime, ZonedDateTime, zone rules and non-ISO calendars; see `runtime/TemporalObject.cpp` and `runtime/TemporalZonedDateTime.cpp` |
| Intl | 81 | 06 | same replay, filter `test/intl402` | locale negotiation, parts/ranges, `Intl.Locale` accessors and data-versioned tables; see `runtime/IntlDateTimeFormat.cpp` and `runtime/IntlLocale.cpp` |
| Language and built-ins | 11 | 04, 05 | same replay, filter `test/language` and the listed `test/built-ins` paths | catch/label parsing, `String.prototype.toLocaleUpperCase`, descriptor paths and the `op_call` execution gap |
| Annex B | 5 | 05 | same replay, filter `test/annexB/built-ins/RegExp` | legacy `RegExp.compile`, subclass and non-regexp receivers, BMP escape timeouts; see `yarr/YarrInterpreter.cpp` |

Representative reproducers:

- `test/built-ins/Temporal/ZonedDateTime/prototype/toString/timezonename-undefined.js`
  — `TypeError: undefined is not a constructor`.
- `test/intl402/DateTimeFormat/prototype/format/proleptic-gregorian-calendar.js`
  — `Unsupported { opcode: "Intl.DateTimeFormat" }`.
- `test/language/statements/class/subclass/builtin-objects/Symbol/new-symbol-with-super-throws.js`
  — `TypeError: The superclass is not a constructor.`
- `test/annexB/built-ins/RegExp/RegExp-leading-escape-BMP.js` — timeout at four
  seconds.

## Harness coverage not yet run

| Suite | Owner | Reproducer | Remaining dependency |
| --- | --- | --- | --- |
| All Test262 modes (raw, strict, module, async) | 01 with the combined replay | `python3 tools/parity/harness.py --run test262-replay` covers the frozen default/onlyStrict screen only | a metadata-aware runner for `flags:` and the `$DONE` harness |
| JSC stress | 01 | `WEBKIT_SOURCE/Tools/Scripts/run-jsc-stress-tests` against the candidate is not wired | the candidate is not a drop-in `jsc` for the stress runner; needs an adapter and pinned expectations |
| Microbenchmarks, SunSpider, JetStream2 | 01 with the combined speed run | `python3 tools/parity/speed_gate.py "$PARITY_PERF_DIR" --mode auto --raw` | a measured run directory with the eleven kernels; the harness and seeded control are in place |
| Tier-entry counters per gate pair | 10 | `python3 tools/parity/tier_entries.py` | counters are recorded from the current stderr stats line; a stable machine-readable format would remove the text parser. The 55 pairs prove behaviour, the table proves entry per case |
| Cross-machine reproducibility | 01 | `python3 tools/parity/repro.py --profile release` | a second host and toolchain; the current check is a same-profile offline rebuild |
