# jsc-rs

An experimental Rust port of [JavaScriptCore](https://github.com/WebKit/WebKit/tree/6468bf53e0a3a1fb364fc0bd894b35dbc50af01b/Source/JavaScriptCore),
the JavaScript and WebAssembly engine in WebKit.

Run JavaScript with the `jsc` shell, inspect its bytecode, or embed a persistent
realm in a Rust or C application. The default build uses the Rust bytecode
interpreter and has no external crate dependencies. It runs without WebKit.
On Linux x86-64 you can also [enable automatic JIT execution](#execution-modes).

**Status at [`2b85fef3`](tools/parity/results/port4/README.md)** · 36 of 40
porting tasks verified. The all-features release passed 35 paired timing
checks against C++ JSC, including 11 shell workloads with automatic tiering.
The same shell in interpreter mode passed 6 of those 11. The remaining
work covers C API compatibility, large RegExp workloads and WebAssembly.
These counts describe selected checks. Full compatibility remains open.
Use trusted inputs only.

[Quick start](#quick-start) · [Execution modes](#execution-modes) · [Modules](#modules) · [Engine overview](#engine-overview) · [Embedding](#embedding) · [Testing](#testing) · [Results](tools/parity/results/port4/README.md) · [Licensing](#licensing)

## Quick start

Install [rustup](https://rustup.rs/). The repository pins the compiler and
tools in [rust-toolchain.toml](rust-toolchain.toml). Linux x86-64 is the
primary development platform.

```sh
git clone https://github.com/project-oxreact/jsc-rs.git
cd jsc-rs
cargo build --locked --release
target/release/jsc -e 'print([2, 3, 7].map(x => x * x).join(", "))'
# 4, 9, 49
```

To see what the compiler emits, pass `-d`. The bytecode listing goes to
standard error. `--print-result` writes the final value to standard output.

```sh
printf '%s\n' 'let n = 6; n * 7' | target/release/jsc -d --print-result -
# 42
```

You can also pass a UTF-8 script file directly. The shell allows 10 million
instructions by default. Set a smaller budget with `--max-instructions N`.
This limits VM work, but individual builtins can still consume substantial
time or memory. The shell is not a sandbox.

## Execution modes

Cargo features determine what the binary contains. A separate shell flag
selects how to run JavaScript. Even an all-features build starts in the
interpreter when you omit the tier flag.

For automatic tiering on Linux x86-64, build with `baseline-jit` and run
with `--auto-jit`. The shell prints the result on stdout and counters on stderr.

```sh
cargo build --locked --release --features baseline-jit
target/release/jsc --auto-jit --auto-jit-stats -e '
  function add(n) { return n + 1; }
  let x = 0;
  for (let i = 0; i < 1000; ++i) x = add(x);
  print(x);
'
# 1000
```

Check `baseline_entries`, `baseline_osr`, `ftl_entries` and `ftl_osr` for
actual execution. OSR means the VM entered compiled code partway through a
loop. A compilation count alone does not establish that the code ran.

| JavaScript mode | Cargo feature | Shell flags | What runs |
| --- | --- | --- | --- |
| Interpreter | None required | Omit tier flags | Rust bytecode interpreter |
| Automatic | `baseline-jit` | `--auto-jit --auto-jit-stats` | Baseline and promotion to FTL where eligible |
| Baseline | `baseline-jit` | `--baseline-jit --baseline-jit-stats` | Native code for eligible functions and loops |
| FTL | `baseline-jit` | `--ftl-jit --ftl-jit-stats` | Native code for selected hot scalar functions and loops |
| DFG | `dfg-tier` | `--dfg-tier --dfg-tier-stats` | Optimized data-flow graphs evaluated in Rust |

Select one JavaScript mode per invocation. Baseline and FTL use the Linux
x86-64 native backend. The VM can fall back to the interpreter.

Two other features affect the runtime independently of the JavaScript mode.

- `wasm-b3` enables B3 for eligible WebAssembly code. Combine it with
  `baseline-jit` for native execution on Linux x86-64. Use
  `--wasm-tier-report` to inspect per-function decisions. Pass both
  `--useBBQJIT=false --useOMGJIT=false` to force Wasm interpretation.
- `system-icu` loads system ICU for [time zones](src/date_zone.rs) and
  enables [Unicode normalization](src/string_normalize.rs) on Linux.
  Locale and time zone results depend on the installed data. See the
  [matched and portable build comparisons](tests/parity2_06_evidence/README.md).

`--release` uses Cargo's release profile. [Cargo.toml](Cargo.toml) sets
`default = []` and has no custom release profile. Enabling the JIT by
default on supported platforms and evaluating fat LTO with one codegen
unit are future build decisions.

## Modules

The shell resolves imports against a map of source files you supply.
This example uses two [included modules](tests/shell_modules). The entry
module imports the same dependency twice, once statically and once with
`import()`. The dependency runs once.

```sh
target/release/jsc --module-source answer.js=tests/shell_modules/answer.js \
  --module-file=tests/shell_modules/entry.js
# dependency
# 42 42 entry.js
```

Ordinary scripts can use the same map for dynamic imports.

```sh
target/release/jsc --module-source answer.js=tests/shell_modules/answer.js \
  -e 'import("./answer.js").then(ns => print(ns.value))'
# dependency
# 42
```

Use `-m` for an inline module or a module on standard input. Repeat
`--module-source ID=FILE` for each dependency. Relative imports resolve
from the caller's virtual ID. Imports never trigger automatic disk or
network access.

The separate [`load()` shell helper](tests/shell_load.rs) lets file-based
scripts on Linux x86-64 load scripts within the entry directory tree.
Inline scripts, standard input, modules, and scripts with a module map
have no such file access.

## Engine overview

| Area | What you can explore |
| --- | --- |
| Language | The [lexer](src/lexer.rs), [parser](src/parser.rs), and [compiler](src/compiler.rs) handle features including [classes](tests/classes.rs), [iterators](tests/iterator_helpers.rs), and [async generators](tests/async_generators.rs). |
| Execution | The [interpreter](src/interpreter.rs) runs [bytecode](src/bytecode/schema.rs). The [module loader](src/modules.rs) supports live bindings, dynamic import, and top-level `await`. |
| Runtime | Explore [objects](src/objects.rs), [regular expressions](src/regexp.rs), [typed arrays](src/typed_methods.rs), [shared buffers](tests/shared_buffers.rs), and [garbage collection](src/heap.rs). |
| Intl and Temporal | Explore [locale services](tests/parity2_06_services.rs), [calendar arithmetic](tests/parity2_07_calendars.rs) and [zoned date-time tests](tests/parity2_07_temporal_zoned_date_time.rs). |
| WebAssembly | The [validator](src/wasm_validate.rs) and [executor](src/wasm_exec.rs) support [JS imports](tests/wasm_function_import_vm.rs), selected [SIMD](tests/parity2_09_simd.rs) and [GC](tests/parity2_09_gc.rs) operations. [Tier tests](tests/parity2_09_tiers.rs) distinguish native execution from fallback. |
| Compiler tiers | Inspect [automatic tier selection](src/auto_tier.rs), [Baseline](src/baseline.rs), [DFG](src/dfg.rs), [FTL](src/ftl/mod.rs), [B3](src/b3.rs) and [Air](src/air.rs). |
| Diagnostics | Use `--gc-stats` for collection and pause data or `--observe-out=events.jsonl` for [offline execution events](tests/shell_observation.rs). |

A host application supplies browser facilities such as the DOM, networking
and rendering.

## Embedding

### Rust

The [compiler](src/compiler.rs) accepts UTF-16 source. Each execution
takes an instruction budget and returns a JavaScript value or an error.

```rust
use jsc_rs::compiler::compile;

fn main() {
    let source: Vec<u16> = "6 * 7".encode_utf16().collect();
    let script = compile(&source).expect("compile script");
    let result = script.execute_value(1_000).expect("execute script");
    assert_eq!(result.to_string(), "42");
}
```

For repeated calls, [`application::Context`](src/compiler/application.rs)
keeps a realm alive between events. The returned handle belongs to that
context. The following example retains a closure and calls it twice.

```rust
use jsc_rs::application::{Context, Primitive};

fn main() {
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let source: Vec<u16> = "let n = 0; (x => n += x)".encode_utf16().collect();
    let add = app.evaluate(&source, 10_000).unwrap();
    for expected in [2.0, 4.0] {
        let result = app.call(&add, &[Primitive::Number(2.0)], 10_000).unwrap();
        assert_eq!(result.value().as_scalar().unwrap().as_number(), Some(expected));
    }
}
```

With `baseline-jit`, eligible retained calls warm up automatically.
Use `scalar_tier_stats()` to see compiled entries, exits and host forwarding.
See the [application tests](tests/application.rs) for host callbacks,
exceptions and instruction budgets.

Run `cargo doc --no-deps --open` to browse the Rust API. The
[module examples](src/modules.rs) show how to link a graph from memory.
[Module turn tests](tests/module_turns.rs) demonstrate how a host can
pause execution between jobs and resume it with a shared budget.

### C

The Linux x86-64 build provides a subset of the JavaScriptCore C API.
Compile against the reference JavaScriptCore headers and link with
`-Ltarget/release -ljsc_rs`. Start with the [C client](src/embedding/client.c)
and review the [API and lifetime limits](src/embedding.rs).

Each global context has a persistent realm. Scripts share bindings and the
global object within that context. The [reentry client](src/embedding/reentry.c)
installs C callbacks, updates a protected JavaScript object, collects garbage
and calls a script function from C. It checks identity across nested throws
and repeats the sequence in a second realm. Ordinary objects support live
JSON serialization and enumeration. [Typed array tests](tests/parity2_02_typed.rs)
cover overlapping views, detachment, resizing and external storage.
[Class tests](tests/parity2_03_classes.rs) compare callbacks, descriptors
and custom globals with native JSC. Exported symbols alone do not guarantee
compatible behavior for every caller.

## Testing

For a first check, run the shell, module, and WebAssembly tests.

```sh
cargo test --release --test shell --test modules --test wasm_vm
```

The porting approach draws on [Rust Anything](https://github.com/erkamyaman/rust-anything).
We used its principles to break the port into small pieces, run the same
inputs through Rust and the original engine, and keep regression cases
for differences in results, exceptions, and observable side effects.

The reference is WebKit revision
[`6468bf53e0a3`](https://github.com/WebKit/WebKit/tree/6468bf53e0a3a1fb364fc0bd894b35dbc50af01b).
Many tests use checked-in examples and expected output. Tests marked
`#[ignore]` can require a separate native build, upstream fixtures, or
platform-specific tools. For example, the [module syntax tests](tests/check_module_syntax.rs)
can compare diagnostics with a native shell. Set `NATIVE_JSC` to a
resource-limited wrapper around the reference shell, then run this check.

```sh
cargo test --release --test check_module_syntax -- --include-ignored
```

Other comparisons may require `WEBKIT_SOURCE` for the WebKit checkout and
`WEBKIT_RELEASE` for the native build directory. Each test describes its
requirements. Passing these comparisons establishes behavior for the
cases exercised. Full compatibility and performance parity remain open.

The [parity harness](tools/parity/README.md) compares eleven scripts in
five execution modes and runs thirteen paired C clients. The
[offline Test262 runner](tools/parity/port3/README.md) reads the pinned
WebKit checkout. A single file can contribute multiple execution variants.

The [integration checkpoint](tools/parity/results/port4/README.md)
records the tested revision, paired timings, selected Test262 results
and outstanding tasks. The [earlier full Test262 comparison](tools/parity/results/port3/README.md)
covers a different revision. See the [completion plan](tools/parity/port3/PLAN.md)
for the broader release criteria.

## Licensing

Original jsc-rs code is licensed under [BSD 3-Clause](LICENSE). Adaptations
from WebKit retain their applicable copyright notices and license terms.
See [NOTICE](NOTICE), [COPYING.LIB](COPYING.LIB), [LICENSE-ICU](LICENSE-ICU),
and the notices in the source tree.
