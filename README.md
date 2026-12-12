# jsc-rs

An experimental Rust port of JavaScriptCore, targeting Linux x86-64 first.
The shell compiles a subset of JavaScript to the bytecode format of
[WebKit 6468bf53e0a3](https://github.com/WebKit/WebKit/tree/6468bf53e0a3a1fb364fc0bd894b35dbc50af01b/Source/JavaScriptCore).
The Rust interpreter executes the resulting instructions without loading a
native JavaScript engine.

## Run a script

Install the toolchain in `rust-toolchain.toml` with rustup. The default
build uses the Rust standard library and has no external crate dependencies.

```sh
cargo build --release
target/release/jsc -e 'let s=0; for(let i=0;i<=100;i++) s+=i; print(s,Math.sqrt(81))'
# 5050 9
target/release/jsc -d --print-result -e 'let n=6; n * 7'
# 42 on stdout, decoded instructions on stderr
```

Pass one UTF-8 filename or pipe a script to stdin. The default instruction
budget is 10 million per script. Use `--max-instructions N` to change it. A source file is parsed and compiled
before execution, so a compilation failure produces no script output.

A script can pass an object or an array through a function call.

```sh
target/release/jsc -e '
  function sum(a) {
    let s = 0;
    for (let i = 0; i < a.length; i++) s += a[i];
    return s;
  }
  let o = {scores: [2, 3]};
  o.scores.push(7);
  print(o.scores.join("+"), sum(o.scores));
'
# 2+3+7 12
```

## Execution coverage

The shell runs numbers, booleans, null, undefined, UTF-16 strings, template
literals, plain data objects and sparse arrays. It supports direct calls to
top-level functions, recursion, branches, classic loops, throw and catch.
Selected Math, Number, String and Array methods are bound directly. The
interpreter uses a tracing heap for object properties and roots references
held in registers. Large string concatenations share immutable storage.

The parser accepts more constructs than the compiler can run. Classes,
general closures, prototype dispatch, coercions, binding and completion
semantics are incomplete. Unsupported cases can fail during compilation
or execution. The shell has no optimizing JIT, inspector or full ECMAScript
runtime. Do not use this early port for untrusted scripts.

Library modules also cover parts of BigInt, JSON, Date, Map and Set,
regular expressions, typed storage, promises and Wasm validation. These
APIs have separate tests. Shell coverage is narrower. The optional
`system-icu` Cargo feature uses the Linux system ICU library for time zones.

## Embedding

The release build produces `libjsc_rs.rlib`, `libjsc_rs.so` and `jsc`.
In Rust, pass a UTF-16 slice to `jsc_rs::compiler::compile` and call
`execute_value` with an instruction budget. Use `cargo doc --no-deps`
for individual module limits.

For C clients, build against the pinned JavaScriptCore headers and link
`-ljsc_rs`. The Linux x86-64 subset includes string handles, contexts,
syntax checking, script evaluation, primitive conversions and read-only
snapshots of returned objects and arrays. Evaluations use independent
global environments. Keep a context alive while using its values. Handles
belong to the library that issued them. See [the C client](src/embedding/client.c)
and [the embedding module](src/embedding.rs) for examples and storage limits.
Full C ABI compatibility remains open.

## Verify

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS=-Dwarnings cargo doc --no-deps
```

For differential tests, build the pinned WebKit checkout separately with
Clang, CMake and Ninja. WebKit's JSCOnly build dependencies must be
installed. Include `JSTests/stress` in the checkout. The following commands run from the jsc-rs root.

```sh
export WEBKIT_SOURCE=/absolute/path/to/WebKit
export WEBKIT_RELEASE=/absolute/path/to/jsc-build
export NATIVE_JSC="$WEBKIT_RELEASE/bin/jsc"
CC=clang CXX=clang++ cmake -S "$WEBKIT_SOURCE" -B "$WEBKIT_RELEASE" -G Ninja \
  -DPORT=JSCOnly -DCMAKE_BUILD_TYPE=Release -DENABLE_UNIFIED_BUILDS=OFF \
  -DCMAKE_EXPORT_COMPILE_COMMANDS=ON -DENABLE_TOOLS=ON
ninja -C "$WEBKIT_RELEASE" jsc
timeout 600 cargo test --workspace --release -- --include-ignored
```

The C API test builds separate clients against the Rust library and the
native reference. The bytecode schema and value layout are specific to
the pinned configuration. Regenerate the schema when changing that reference.

## Licensing

Original code is covered by [BSD-3-Clause](LICENSE). WebKit adaptations
retain their upstream terms. See [NOTICE](NOTICE), the file headers,
module notices, [COPYING.LIB](COPYING.LIB) and [LICENSE-ICU](LICENSE-ICU).
