# Checking the Linux JavaScriptCore C API

Run these commands from the checkout root with `WEBKIT_RELEASE` pointing to
the pinned C++ build, `KIT` to the parity kit containing `probes/bridge.c`,
and `CARGO_TARGET_DIR` to an absolute build directory. Use a separate directory
for the instrumented Rust library to avoid testing a stale binary.

```sh
cargo build --release --all-features --lib
python3 -I tools/parity/api_boundary.py --library "$CARGO_TARGET_DIR/release" \
    --bridge "$KIT/probes/bridge.c" --out "$CARGO_TARGET_DIR/boundary"

asan="$CARGO_TARGET_DIR-asan"
CARGO_TARGET_DIR="$asan" RUSTFLAGS=-Zsanitizer=address \
    cargo +nightly build --target x86_64-unknown-linux-gnu --all-features --lib
python3 -I tools/parity/api_boundary.py --sanitize \
    --library "$asan/x86_64-unknown-linux-gnu/debug" \
    --bridge "$KIT/probes/bridge.c" --out "$asan/boundary"
```

The runner compiles each client twice against the pinned headers. It verifies
the loaded libraries, saves both streams and exit statuses, and requires a
clean exit with identical stdout and empty stderr. The bridge also has a
fixed expected transcript. The sanitizer pass uses Clang ASan and UBSan on
the C clients, Rust ASan on the candidate, and the stock native library.
Leak detection is disabled because the native library retains global state.

The regular pass produces `coverage.tsv` from the signature tables, exported
symbols and glibc lazy bindings in `bindings.json`. Each row names the clients
to inspect for input, boundary and lifetime assertions. Binding a function
demonstrates that a client used it. The transcript and assertions check its
behavior. For calls without a defined failure return the boundary is a safe
contrast, such as an empty class definition or balanced retain and release.
The retained variants release the initial context reference, collect garbage
and verify a protected marker. They must reproduce the original transcripts.
The null-context client is a separate negative control.
