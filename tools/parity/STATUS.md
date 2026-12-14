# Linux port checkpoint

Rust source at `2dbc6faa` builds on Linux x86-64 with Rust 1.98.1. The work
starts at local revision `c11cc16d`, which includes 13 commits beyond the
finish map's review base. The reference is JSCOnly at WebKit
`6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`. Tests used UTC and C.UTF-8.

## Results

| Check | Observed result |
| --- | --- |
| [Paired JavaScript cases](results/pairs.jsonl) | 11 of 11 matched exit status and both output streams with all features |
| [C clients](clients.sh) | 13 of 13 matched, including [reentry](../../src/embedding/reentry.c) and [persistent state](results/live-rust.txt) |
| [Linux public names](results/public-exports.tsv) | 118 of 118 exported, up from 110 in the map. Typed linkage checks passed |
| Bytecode schema and C layout | Regenerated schema and public ABI probe matched the pinned files byte for byte |
| Library tests with defaults | 2,277 passed, 115 ignored |
| Library tests with all features | 2,432 passed, 129 ignored |
| All 20 finish-map integration targets with all features and ignored cases enabled | 75 passed, 0 ignored |
| [Frozen Test262 sample](results/test262-open.tsv) | Rust exited successfully on 1,661 of 2,048 scripts. Native JSC succeeded on all 2,048 |

The map recorded 1,483 successful Rust exits. The replay gained 178 and
retained every earlier success. The comparison spans all commits since the
map's recorded run. Of 387 open cases, 384 exited with status 1 and three
hit the four-second timeout. The table of open cases includes paths, mode,
prior and current exits and a diagnostic excerpt. Two Temporal groups
account for 277 cases, with 147 under intl402 and 130 under built-ins.

The broader integration run used batches and targeted reruns across several
revisions. Every original failed or unfinished target subsequently passed.
The complete feature and platform matrix still needs a clean run on a
single revision. See the [replay instructions](README.md) for the required
native build, shell wrappers and Test262 inputs.

## Scope and limits

- The C bridge shares live objects and callbacks across evaluation in one
  context. Some typed array operations still use snapshots, and C-created
  constructors have limited script behavior. Source URL and runtime
  diagnostics remain incomplete. See [the API limits](../../src/embedding.rs).
- Script support now includes computed reference ordering, restricted
  function properties, iterator zip and windows, new Intl formatters,
  ISO Temporal.PlainDate and Temporal.Instant. DateTimeFormat has an en-US
  Gregorian rendering snapshot. Collation requires `system-icu`.
- Module cycle evaluation, suspended roots and tier exits have focused
  regressions. The SIMD work covers vector constants, drop and select.
  Other SIMD instructions and compiled paths still have gaps.
- New unsafe code is concentrated in C entry points, callback and handle
  conversions, and ICU dynamic bindings. The linkage and behavior tests
  exercise these boundaries. Sanitizer coverage remains open.
- Full Test262 modes, the complete JSC stress suite, release performance,
  cross-architecture execution and all 3,879 upstream rows in the map need
  independent verification. This checkpoint does not certify full parity.
