# JavaScriptCore completion plan

Start at Rust 49ab9317, pinned WebKit 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b and its imported Test262 revision ebf6ae620a0f292b4845cd4099cb9096735e64ae. Keep the [40 work items](../results/parity2/queue.tsv) and [original diagnostic ledger](../results/parity2/backlog.tsv) as inputs. A passing example never closes its family.

The [integration checkpoint](../results/port4/README.md) records 36 verified
tasks and four open tasks at `2b85fef3`. Use its [task ledger](../results/port4/tasks.tsv)
for reviewed revisions. The [earlier comparison](../results/port3/README.md)
contains the full Test262 run at `65c52396`. The assignments below describe
the starting plan.

## One feedback loop

1. Reproduce the failure or hotspot on the unmodified Rust release. Verify the pinned JSCOnly shell, shared library, headers, source and data hashes. Record both processes independently in UTC and C.UTF-8. Keep stdout, stderr, exit, exception class and phase, traces of observable effects and input hashes. Use a fresh output directory for every tested commit.
2. Use Test262 expectations for the language and pinned C++ JSC for implementation behavior, ABI and speed. Preserve native failures, unsupported features and disagreements as distinct rows. A native disagreement needs triage against the specification. Silence, a timeout, an unsupported exit or a skipped test cannot certify a pass.
3. Reduce each issue to a focused fixture and a negative control. Fix the shared underlying operation with tests for side effects, invalid receivers, abrupt completion, realm boundaries, GC and fallback where applicable. Do not change the instruction budget, remove assertions, disable a feature, cache benchmark answers or replace execution with fixture-specific shortcuts.
4. Each owner uses their existing worktree. Commit small tested slices and report exact commands, observations, trade-offs, rollback and dependencies. The integrator merges compatible changes, replays on one clean revision, and routes failures to owners directly. Keep one record per path, mode and configuration. Carry open counts and reasons forward even when the sampling set expands.
5. Gate each merge on no lost behavior and no new unexplained errors. Use default and affected feature tests, release, formatting and Clippy. Rerun real C clients in separate processes. Build the final matrix from a single source revision. Keep the old behavior available until parity and speed are established. Revert a bad slice independently using git revert.

## Concurrent owners and first deliverables

| Existing session | Immediate objective | Next dependency and exit evidence |
| --- | --- | --- |
| 01 | Metadata-driven Test262 runner for both engines, captures, phases and negative controls | Scale to all applicable imported cases and publish coverage by feature and mode |
| 02 | Profile persistent application calls and remove avoidable call overhead | Paired warm calls, callbacks, reentry and retained handle lifetimes |
| 03 | Intl.DisplayNames with brand, options and locales | Locale data and full DisplayNames coverage, then C class hierarchy and platform clients |
| 04 | Non-ISO Temporal calendar identification and field conversion | Calendar services shared by partial dates and DateTimeFormat, then remaining compiler and cache cases |
| 05 | Profile six budget failures and address RegExp or URI hot paths | Default-limit replay, Unicode edge cases and complete string, RegExp and collection tests |
| 06 | Intl.Segmenter with real boundaries and iterable results | Unicode, locale and iterator tests, then DurationFormat and range formatting |
| 07 | Branded Temporal.PlainDateTime integrated with date and time slots | ZonedDateTime with transitions, offset and disambiguation, controlled Now, then calendar and locale arithmetic |
| 08 | Allocation, GC and lifetime costs | Live-set telemetry, stress roots, jobs, modules, weak references, debugger and profiler |
| 09 | Profile and accelerate JSON workloads | Parser and materialization fidelity, then remaining Wasm proposal coverage and SIMD lowering |
| 10 | Polymorphic indexed access and tier transitions | Guard invalidation, deoptimization, native object and call lowering, Wasm crossings |
| Integrator | Rust audit, CPU sampling, Intl.PluralRules, merge and retest | Wire shared APIs, adjudicate regressions, publish raw evidence and feed the next priorities to owners |

## Completion gates

- Run default and strict variants, onlyStrict, noStrict, raw, includes, negative parse, early, resolution and runtime phases, async completion, modules, realms, agents and supported feature flags. Track exclusions with native evidence. Reach zero unexplained applicable failures across the full import. Require no losses in the 4,008 diagnostics, the 55 paired shell cases and the 13 C clients first.
- Run upstream parser, JSC stress, RegExp, JSON, GC, module, Wasm and tier suites. Verify interpreter, baseline, DFG, FTL and automatic entry, exits, reconstructed frames, cache invalidation and lack of repeated side effects with counters. Test API signatures and positive, negative, threading, detachment, exception and lifetime behavior for every supported name. Qualify private, GLib and Cocoa surfaces and every advertised architecture separately.
- Profile before and after on identical inputs. Separate startup, cold compilation, steady state and retained application calls. Check results and checksums before timing. Randomize paired order, constrain CPU affinity, warm up, and retain raw wall and CPU time, memory, code size, compilation, exits and GC pauses. Repeat on an idle host. Benchmark the eleven fresh kernels, WebKit microbenchmarks, SunSpider, JetStream2, real OxReact workloads, C clients and both Wasm crossing directions. Never infer tier entry from a flag.
- Apply the kit's release contract per supported configuration. Require the upper 95% confidence bound on candidate/native ratios to meet the agreed limits. A noisy run is inconclusive. Keep interpreter, auto and opt-in results separate. Investigate any slow family before promotion.
- Build offline with the pinned toolchain and lockfile. Verify notice provenance, exported ABI, layout, platform packages, tests previously ignored, sanitizer runs for unsafe code and reproducibility. Publish exact revision and artifact hashes, feature flags, prerequisite list, signed-off scope and residual gaps. No complete-port claim until all applicable gates pass.

## Dispatch and dependencies

Use the existing ten sessions. Recheck the queue after each merge, replay or failed check. As soon as a prerequisite is verified on the shared revision, offer its highest-priority unblocked task to an idle owner whose files are free. Fast-forward that owner's clean worktree to the prerequisite revision first. Independent owners can continue during a replay. Hold a dependent task if its input regresses or the required data is missing. Return failures to the owner with the reproducer, prior result and exact build. Check outstanding approval prompts before declaring a session idle. Never use elapsed time as evidence that a dependency passed.

Run `python3 tools/parity/port3/ready.py` at the integration revision. The [queue](work.tsv) records narrowly scoped deliverables. A revision marks a completed slice only after review and verification. The script checks ancestry and produces a shortlist, leaving dispatch to the integrator who can see live session state, file ownership and test results. A missing revision, an unresolved dependency or a cycle must never unlock work. The earlier 40-item backlog remains open wherever broader qualification is pending.
If a change is reverted or fails a later replay, clear its verified revision and those of dependent slices. Ancestry alone cannot detect a revert.

Use at least 30 randomized fresh pairs per major case across three clean sessions. Require a time ratio upper 95% confidence bound at most 1.05 for each critical workload and suite geometric mean, and 1.15 for other cases. Check p95 and p99 latency, peak RSS, live bytes, GC pause tails and code memory within 10% by category. Collect at least 10,000 events per interactive scenario and 1,000 collections per GC scenario before evaluating tails. Keep a single loaded-host run diagnostic.
