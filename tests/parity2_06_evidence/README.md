# Intl routed comparisons

`classified.tsv` covers the original 93 frozen and 80 holdout scripts. The
historical exit column comes from `checkpoint.tsv`. The screen compares
exit status and both streams using the kit's original default mode. The
other columns use the pinned Test262 harness with includes in sloppy and
strict mode. Each process receives the same input as its C++ counterpart.
The two disabled columns retain every difference, its owner and dependency.

Run from the repository root with the pinned kit environment and a built
all-features release shell. Set `OFF` to the absolute path of the separate
no-default-features shell. Set `OUT` to a fresh evidence directory.

```sh
export TZ=UTC LC_ALL=C.UTF-8 PYTHONDONTWRITEBYTECODE=1
export NATIVE_JSC="$NATIVE_JSC_BIN"
P=tests/parity2_06_evidence
R="$CARGO_TARGET_DIR/release/jsc"
python "$P/routed.py" --system "$R" --portable "$OFF" --out "$OUT"
diff -u "$P/classified.tsv" "$OUT/classified.tsv"
python "$P/effects.py" --system "$R" --portable "$OFF" --out "$OUT/effects"
python tests/parity2_06_datetime/test_manifest.py -v
python tests/parity2_06_datetime/verify.py --evidence "$OUT"
```

`routed.py` checks the loaded libraries and requires successful positive
and failing negative assertion controls. It writes `binaries.json`, the
path list, and unabridged controls, screen and variant outputs as JSONL.
Unexpected modes, missing inputs, timeouts, crashes and matched-provider
mismatches fail the check.

`constructors.js` extracts UTF-16 code units before printing, including
unpaired surrogates. Each service and tag starts in a fresh process.
Subsequent calls exercise identical options, an abrupt getter, a changed
option, restoration and collection. The test also checks brands, retained
objects and locale methods that invoke intrinsic formatters. `effects.py`
retains raw stdout and stderr per process, script and output hashes and
elapsed times. It records differences on the reduced configuration
separately. The Rust integration test runs the same probes for en-US.

`src/intl/services/versions.json` pins all generated Intl tables and the
Unicode-3.0 notice. Regeneration uses a temporary mirror inside
`CARGO_TARGET_DIR` with no copied data tables. It builds the locale and
zone inventories, date layouts and service tables in dependency order.
Inspect `tables.tsv` for both SHA-256 hashes and license provenance,
and `regeneration.diff` for any content changes. The audit checks the
committed and regenerated file sets in both directions.

## Historical parity2/06 checkpoint

The isolated all-features dev shell at b177b8de matched 65 of the 173
agent 06 backlog cases. The c805558e dev shell matched zero on this
failure-only selection. All 173 native executions exited successfully.
The matches comprise 37 of 59 DateTimeFormat, 25 of 25 Locale and 3 of
3 Intl cases. These counts exclude the integration branch's later work.

Each row in checkpoint.tsv identifies its pinned Test262 path, mode and
process statuses. Exact means identical exit status, stdout and stderr
bytes in separate shell processes. The diagnostic is a shortened candidate
preview. Owner and dependency are proposed routing for unmatched cases,
not proof that a single change will suffice. The paired JS fixtures under
tests/parity2_06_datetime also check output and side effects directly.
There are no release timing claims.

Run from the repository root with KIT, WEBKIT_SOURCE, NATIVE_JSC and both
dev shells available. The replay reads WebKit Git objects at
6468bf53e0a3a1fb364fc0bd894b35dbc50af01b, loads sta.js and assert.js,
checks passing and failing assertion controls and applies a four-second
per-process timeout. Timeouts are recorded, never dropped.

```sh
export TZ=UTC LC_ALL=C.UTF-8 PYTHONDONTWRITEBYTECODE=1
D=tests/parity2_06_evidence
python "$D/replay.py" "$BEFORE" >before.tsv
python "$D/replay.py" "$AFTER" >after.tsv
python "$D/classify.py" before.tsv after.tsv >result.tsv
diff -u "$D/checkpoint.tsv" result.tsv
```

### Historical data and licensing

ICU 78.3, CLDR 48.0, Unicode 17.0 and ICU tzdata 2026a supplied the
generated data. The generators use the pinned shell and local ICU.
All generated service inventories and date pattern and name tables
use the Unicode license in src/interpreter/object/intl/LICENSE-UNICODE.
Generator scripts are BSD-3-Clause. WebKit notices remain in the Rust
modules. The system-icu path adds unsafe C bindings in date_zone/icu.rs
and intl_date_time_format/icu.rs. Runtime ICU data can differ by system.
At that checkpoint the portable implementation had a smaller locale, calendar, clock and
interval pattern set and did not compute named-zone transitions.

```sh
(cd src/intl/services && python generate.py)
(cd src/intl_date_time_format && python generate.py)
git diff --exit-code -- src/intl/services src/intl_date_time_format
```
