# jsc-rs

**jsc-rs** is a standalone Rust port of [JavaScriptCore](https://github.com/WebKit/WebKit/tree/6468bf53e0a3a1fb364fc0bd894b35dbc50af01b/Source/JavaScriptCore),
WebKit’s JavaScript and WebAssembly engine. The default build uses the Rust
standard library and runs independently of WebKit.

## What works

- **Run JavaScript** from a file, standard input or the command line. Load
  [ES modules](#modules) with static imports, dynamic `import()` and top-level `await`.
- **Call [WebAssembly](#webassembly) from JavaScript.** Instantiate a module,
  call its exports, pass in JavaScript functions and share memory.
- **[Embed the engine](#embedding) in Rust or C.** Keep a JavaScript context
  alive across calls, retain closures and register host callbacks.
- **[Inspect execution](#execution-modes)** from bytecode to native code.
  On Linux x86-64, the default build automatically promotes eligible hot
  code to the JIT. You can trace tier changes and measure garbage collection.

[Quick start](#quick-start) · [Engine overview](#engine-overview) · [Testing](#testing) · [Results](tools/parity/results/port4/wasm-review.md) · [Known limitations](#known-limitations) · [Licensing](#licensing)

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

To run a UTF-8 script, use `target/release/jsc path/to/script.js`.
The default budget is 10 million instructions. Set a smaller budget with
`--max-instructions N`. Use [trusted inputs only](#known-limitations).

## Execution modes

The default Cargo features are `baseline-jit`, `dfg-tier` and `wasm-b3`.
On Linux x86-64 the shell and ordinary Rust `Script` executions automatically
select tiers as code warms up. Add `--auto-jit-stats` to see counters on stderr.

```sh
target/release/jsc --auto-jit-stats -e '
  function add(n) { return n + 1; }
  let x = 0;
  for (let i = 0; i < 1000; ++i) x = add(x);
  print(x);
'
# 1000
```

Check `baseline_entries`, `baseline_osr`, `ftl_entries` and `ftl_osr` for
actual execution. OSR means the VM entered compiled code partway through a
loop.

| JavaScript mode | Cargo feature | Shell flags | What runs |
| --- | --- | --- | --- |
| Interpreter | None required | `--no-jit` | Rust bytecode interpreter for JavaScript and WebAssembly |
| Automatic | `baseline-jit` | Omit tier flags or use `--auto-jit` | Baseline and promotion to FTL, with DFG fallback when built |
| Baseline | `baseline-jit` | `--baseline-jit --baseline-jit-stats` | Native code for eligible functions and loops |
| FTL | `baseline-jit` | `--ftl-jit --ftl-jit-stats` | Native code for selected hot scalar functions and loops |
| DFG | `dfg-tier` | `--dfg-tier --dfg-tier-stats` | Optimized data-flow graphs evaluated in Rust |

Select one JavaScript mode per invocation. Baseline and FTL use the Linux
x86-64 native backend. The DFG tier can evaluate optimized graphs in Rust.
Look for `graph_entries` and `graph_osr` in the statistics to see when it runs.

For a build without JIT tiers use `cargo build --release --locked --no-default-features`.
For JavaScript interpreter comparisons in Rust, use `Script::execute_interpreted_value`
or `Script::execute_interpreted_with_output_result`. Wasm has its own policy.

Two other features affect the runtime independently of the JavaScript mode.

- `wasm-b3` enables B3 for eligible WebAssembly code. Combine it with
  `baseline-jit` for native execution on Linux x86-64. Use
  `--wasm-tier-report` to inspect per-function decisions. Pass both
  `--useBBQJIT=false --useOMGJIT=false` to force Wasm interpretation.
- `system-icu` is optional. It loads system ICU for [time zones](src/date_zone.rs) and
  enables [Unicode normalization](src/string_normalize.rs) on Linux.
  Locale and time zone results depend on the installed data. See the
  [matched and portable build comparisons](tests/parity2_06_evidence/README.md).

The [release profile](Cargo.toml) requests optimization level 3, fat link-time
optimization (LTO) and one codegen unit.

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
from the caller's virtual ID.

The separate [`load()` shell helper](tests/shell_load.rs) lets file-based
scripts on Linux x86-64 load scripts within the entry directory tree.

## WebAssembly

This module exports a function that adds two 32-bit integers. The shell
compiles the bytes, creates an instance and calls `add` from JavaScript.

```sh
target/release/jsc -e '
  const bytes = new Uint8Array([
    0, 97, 115, 109, 1, 0, 0, 0,
    1, 7, 1, 96, 2, 127, 127, 1, 127,
    3, 2, 1, 0,
    7, 7, 1, 3, 97, 100, 100, 0, 0,
    10, 9, 1, 7, 0, 32, 0, 32, 1, 106, 11
  ]);
  const module = new WebAssembly.Module(bytes);
  const instance = new WebAssembly.Instance(module);
  print(instance.exports.add(19, 23));
'
# 42
```

The [opcode tests](tests/parity2_09_matrix.rs) compare results, validation
errors and traps with C++ JavaScriptCore across 28 opcode families.
The [tier counters](tools/parity/results/port4/wasm-tiers.tsv) show which
programs entered native code.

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

On Linux x86-64, use the JavaScriptCore C API to create a context and run scripts.
Compile against the reference JavaScriptCore headers and link with
`-Ltarget/release -ljsc_rs`. Start with the [C client](src/embedding/client.c)
and review the [object lifetime rules](src/embedding.rs).

Each global context has a persistent realm. Scripts share bindings and the
global object within that context. The [reentry client](src/embedding/reentry.c)
installs C callbacks, updates a protected JavaScript object, collects garbage
and calls a script function from C. It checks identity across nested throws
and repeats the sequence in a second realm. Ordinary objects support live
JSON serialization and enumeration. [Typed array tests](tests/parity2_02_typed.rs)
cover overlapping views, detachment, resizing and external storage.
[Class tests](tests/parity2_03_classes.rs) compare callbacks, descriptors
and custom globals with native JSC.

## Testing

For a first check, run the shell, module and WebAssembly tests.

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
requirements.

The [parity harness](tools/parity/README.md) compares eleven scripts in
five execution modes and runs thirteen paired C clients. The
[offline Test262 runner](tools/parity/port3/README.md) reads the pinned
WebKit checkout. A single file can contribute multiple execution variants.

The [integration checkpoint](tools/parity/results/port4/README.md) reports
55 matching shell comparisons and 13 matching C clients. A later
[WebAssembly review](tools/parity/results/port4/wasm-review.md) records
opcode coverage, selected Test262 results and [35 paired performance
comparisons](tools/parity/results/port4/timings-final.tsv) against C++ JSC.
The [full Test262 comparison](tools/parity/results/port3/README.md)
covers an earlier revision. See the [completion plan](tools/parity/port3/PLAN.md)
for the broader release criteria.

## Known limitations

- **Trusted inputs only.** The shell is experimental and provides no security
  sandbox. The instruction budget bounds VM work. Individual builtins can
  still consume substantial time or memory.
- **Compatibility.** Some JavaScript and WebAssembly cases still differ from
  C++ JSC, including deferred imports, typed array operations, Wasm traps and
  memory growth. See the [recorded failures](tools/parity/results/port4/wasm-review.md#compatibility-gaps)
  for details, including a known failure in the module tests involving
  global bindings shared with `eval`.
- **Platforms and performance.** Native JIT execution targets Linux x86-64.
  Other platforms default to the JavaScript interpreter. Some functions and
  operations use the interpreter or runtime helpers even with the JIT enabled.
  The [timings](tools/parity/results/port4/wasm-review.md#performance) cover
  selected workloads. Application performance varies.
- **Host environment.** The host supplies the DOM, networking and rendering.
  Imports use the supplied module map and never fetch files or URLs.
  `load()` is unavailable to inline scripts, standard input, modules and
  scripts with a module map.
- **C API.** The [Linux x86-64 implementation](src/embedding.rs) covers a
  subset of JavaScriptCore’s API. Check object lifetime, supported property
  types and graph size limits before integrating an existing client.

## Licensing

Original jsc-rs code is licensed under [BSD 3-Clause](LICENSE). Adaptations
from WebKit retain their applicable copyright notices and license terms.
See [NOTICE](NOTICE), [COPYING.LIB](COPYING.LIB), [LICENSE-ICU](LICENSE-ICU),
and the notices in the source tree.
