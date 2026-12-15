# Linux port checkpoints

See the [integration checkpoint](results/port4/README.md) for the verified
task list, active limitations and measurements at `2b85fef3`.

The [initial integrated results](results/parity2/README.md) cover the combined
work of all ten workstreams. The tables below describe the earlier harness
checkpoint at the revision in [its summary](results/summary.json).

Rust source builds on Linux x86-64 with the pinned toolchain. The reference is
JSCOnly at WebKit `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`. Tests used UTC and
C.UTF-8.

## Profile contract

`capture.sh` and `clients.sh` resolve exactly one profile directory,
`$CARGO_TARGET_DIR/$PARITY_PROFILE` (release by default). The candidate shell,
the candidate engine library and every C probe come from that directory.
`profile.py` hashes both artifacts, requires them to share a directory, verifies
the C loader resolves that exact library, and checks the pinned native shell and
library against `webkit-pin.json`. A split debug/release profile, a missing
library or a foreign library fails before any result is written.

The recorded gate runs the eleven cases through the interpreter, Baseline, DFG,
FTL and automatic tier selectors: 55 pairs. The reference is recorded once per
case without candidate tier flags; a flag alone proves no tier entry.

## Results

| Check | Observed result |
| --- | --- |
| [Paired JavaScript cases](results/pairs.jsonl) | 55 of 55 matched exit status and both streams, release, all features |
| [Recorded replay](expected.jsonl) | 55 of 55 reference rows present and green |
| [C clients](results/live-rust.txt) | 13 of 13 matched, including reentry and persistent state |
| [Linux public names](results/public-exports.tsv) | 118 of 118 public names exported; 12 extra dynamic symbols |
| [Locked rebuild](results/repro.json) | `Cargo.lock` has one package; offline locked rebuild left both hashes unchanged |
| [Feature matrix](results/feature-matrix.tsv) | default, baseline-jit, dfg-tier, wasm-b3, system-icu and all-features compiled and passed the targeted tests at one revision |
| [Seeded slowdown](results/speed-negative-control.tsv) | lower 95% bound 1.97, upper 2.02, gate exited nonzero with `slow` |
| [Tier entries](results/tier-entries.tsv) | 44 mode/case rows, identical behaviour; `hot` entered all four tiers, the other cases recorded zero honestly |
| [Frozen Test262 sample](results/test262-open.tsv) | 387 open rows, all classified: 290 Temporal, 81 Intl, 11 language, 5 Annex B |
| [Application scenarios](results/application.tsv) | 6 of 6 OxReact mount/update scenarios matched Node |
| [Coverage report](results/coverage.md) | 55 green pairs, 13 clients, 0 lost, 0 unclassified |

The 387 open rows are the frozen sample's unresolved cases, not a completion
percentage. `report.py` classifies every row and fails on an unclassified or
newly lost case.

## Scope and limits

- The C bridge shares live objects and callbacks across evaluation in one
  context. Some typed array operations still use snapshots, and C-created
  constructors have limited script behavior. Source URL and runtime diagnostics
  remain incomplete. See the API limits in `src/embedding.rs`.
- Script support includes computed reference ordering, restricted function
  properties, iterator zip and windows, new Intl formatters, ISO
  Temporal.PlainDate and Temporal.Instant. DateTimeFormat has an en-US Gregorian
  rendering snapshot. Collation requires `system-icu`.
- Full Test262 modes, the complete JSC stress suite, microbenchmarks,
  SunSpider, JetStream2, release performance and cross-architecture execution
  remain open. The reusable `harness.py` suite catalogue names the missing
  prerequisites instead of skipping them.
- The reproducible-build check is a same-profile offline rebuild, not a
  bit-for-bit proof across machines.
- New unsafe code is concentrated in C entry points, callback and handle
  conversions, and ICU dynamic bindings. Sanitizer coverage remains open.
