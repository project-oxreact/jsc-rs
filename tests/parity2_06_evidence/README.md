# Intl checkpoint on parity2/06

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

## Data and licensing

ICU 78.3, CLDR 48.0, Unicode 17.0 and ICU tzdata 2026a supplied the
generated data. The generators use the pinned shell and local ICU.
All generated service inventories and date pattern and name tables
use the Unicode license in src/interpreter/object/intl/LICENSE-UNICODE.
Generator scripts are BSD-3-Clause. WebKit notices remain in the Rust
modules. The system-icu path adds unsafe C bindings in date_zone/icu.rs
and intl_date_time_format/icu.rs. Runtime ICU data can differ by system.
The portable implementation has a smaller locale, calendar, clock and
interval pattern set and does not compute named-zone transitions.

```sh
(cd src/intl/services && python generate.py)
(cd src/intl_date_time_format && python generate.py)
git diff --exit-code -- src/intl/services src/intl_date_time_format
```
