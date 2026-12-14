# jsc-rs

An experimental Rust port of [JavaScriptCore](https://github.com/WebKit/WebKit/tree/6468bf53e0a3a1fb364fc0bd894b35dbc50af01b/Source/JavaScriptCore),
the JavaScript and WebAssembly engine in WebKit.

The `jsc` shell compiles JavaScript to bytecode and runs it in a Rust virtual
machine. You can inspect the bytecode, embed the interpreter in a Rust
program, or experiment with the Baseline JIT on Linux x86-64. The default
build has no external crate dependencies and runs without WebKit installed.

**Status** — The engine supports a subset of JavaScript and WebAssembly.
Language compatibility, the C API, and native code generation are works in
progress. Use trusted inputs only.

[Quick start](#quick-start) · [Modules](#modules) · [Engine overview](#engine-overview) · [Embedding](#embedding) · [Testing](#testing) · [Licensing](#licensing)

## Quick start

Install [rustup](https://rustup.rs/). The repository pins the compiler and
tools in [rust-toolchain.toml](rust-toolchain.toml). Linux x86-64 is the
primary development platform.

```sh
git clone https://github.com/project-oxreact/jsc-rs.git
cd jsc-rs
cargo build --release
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
| WebAssembly | The [validator](src/wasm_validate.rs) and [interpreter](src/wasm_exec.rs) support a subset of modules, including [calls across the JavaScript boundary](tests/wasm_function_import_vm.rs). |
| Compiler tiers | [Baseline](src/baseline.rs) can run selected hot functions and loops. The [DFG](src/dfg.rs), [B3](src/b3.rs), and [Air](src/air.rs) components are under development. |

The project targets engine behavior and embedding APIs. A host application
supplies browser facilities such as the DOM, networking, and rendering.

### Optional features

- **`baseline-jit`** enables experimental native execution on Linux x86-64.
  The shell still defaults to the interpreter. Pass `--baseline-jit` to opt
  in and `--baseline-jit-stats` to see which paths ran.
- **`system-icu`** enables [local time zones](src/date_zone.rs) on Linux
  and macOS. On Linux, it also enables [Unicode normalization](src/string_normalize.rs)
  through the system ICU library.

```sh
cargo build --release --features baseline-jit
target/release/jsc --baseline-jit --baseline-jit-stats -e '
  function add(n) { return n + 1; }
  let x = 0;
  for (let i = 0; i < 1000; ++i) x = add(x);
  print(x);
'
# 1000
```

A positive `entries` count indicates that the VM entered compiled code.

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
JSON serialization and enumeration. Specialized objects such as typed arrays
still use snapshots for some operations.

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

The [parity gate](tools/parity/README.md) records an eleven-case ledger
against the pinned native shell, replays it through the interpreter, Baseline,
DFG, FTL and automatic tier selectors (55 pairs), and compares it with the Rust
candidate in separate processes. It audits one release-or-debug profile, hashes
both shells and both engine libraries, and runs thirteen paired C clients. It
refuses an empty or truncated case set, a split profile and a foreign library,
and keeps known failures red. The [latest Linux checkpoint](tools/parity/results/port3/README.md)
includes the imported Test262 comparison, open failures and speed measurements.
See the [completion plan](tools/parity/port3/PLAN.md) for the remaining gates.

## Licensing

Original jsc-rs code is licensed under [BSD 3-Clause](LICENSE). Adaptations
from WebKit retain their applicable copyright notices and license terms.
See [NOTICE](NOTICE), [COPYING.LIB](COPYING.LIB), [LICENSE-ICU](LICENSE-ICU),
and the notices in the source tree.
