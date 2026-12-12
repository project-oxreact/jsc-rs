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
budget is 10 million per script. A source file is parsed and compiled
before execution, so a compilation failure produces no script output.

## Execution coverage

The executable supports scalar values (numbers, booleans, null and
undefined), mutable and constant bindings, numeric and bitwise operations,
comparisons, short-circuiting, conditional expressions, blocks, if/else,
while and classic for loops, break and continue. It binds `print` and
selected `Math` operations directly. The parser accepts more constructs
than the compiler can run. Binding and completion semantics are incomplete.
Unsupported syntax or execution paths can return an error.

Several library components are tested independently. These include
UTF-16 string operations, BigInt arithmetic, JSON, dates, property
descriptors, sparse arrays, Map and Set storage, typed storage, promise
jobs, a tracing heap and scoped roots. The Wasm module reader checks
structure. It does not execute Wasm. The public C string API is available
for isolated clients. Keep handles within the library that created them.

This is an early port. A complete ECMAScript runtime, production GC,
optimizing JIT tiers, WebAssembly execution, inspector integration and
full C ABI compatibility remain open. Do not use it for untrusted scripts.

## Verify

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS=-Dwarnings cargo doc --no-deps
```

For differential tests, build the pinned WebKit checkout separately with
Clang, CMake and Ninja. WebKit's JSCOnly build dependencies must be
installed. The following commands run from the jsc-rs root.

```sh
export WEBKIT_RELEASE=/absolute/path/to/jsc-build
export NATIVE_JSC="$WEBKIT_RELEASE/bin/jsc"
CC=clang CXX=clang++ cmake -S /path/to/WebKit -B "$WEBKIT_RELEASE" -G Ninja \
  -DPORT=JSCOnly -DCMAKE_BUILD_TYPE=Release -DENABLE_UNIFIED_BUILDS=OFF \
  -DCMAKE_EXPORT_COMPILE_COMMANDS=ON -DENABLE_TOOLS=ON
ninja -C "$WEBKIT_RELEASE" jsc
timeout 180 cargo test --workspace --release -- --include-ignored
```

The C API test builds separate clients against the Rust library and the
native reference. The bytecode schema and value layout are specific to
the pinned configuration. Regenerate the schema when changing that reference.

## Licensing

Original code is covered by [BSD-3-Clause](LICENSE). WebKit adaptations
retain their upstream terms. See [NOTICE](NOTICE), the file headers,
module notices, [COPYING.LIB](COPYING.LIB) and [LICENSE-ICU](LICENSE-ICU).
