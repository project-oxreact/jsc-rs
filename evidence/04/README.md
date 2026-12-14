# 04 integration checkpoint

Rust dev with all features at 771cddc4, WebKit 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
The native binary SHA-256 was 2e8f9bb94a1877455baf72005265005db237ac7d001d605c3684b9d29f0910b1.
The Rust binary SHA-256 was e6e6fe83d2c793f613543b7494d06ce97ade31fb114f280aab53bf5f5ba8d986.
All commands run at the repository root with the pinned kit environment.

```sh
export CARGO_TARGET_DIR=/tmp/parity2-04 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=2
out="$CARGO_TARGET_DIR"
cargo test --all-features --no-fail-fast --test finish_04_references --test finish_04_scalar_globals --test destructuring --test classes --test finish_07_temporal_instant --test finish_07_temporal_plain_date --test parity2_04_language --test parity2_04_partial_date --test parity2_04_link --test compilation_layout --test reparse -- --include-ignored
cargo test --all-features --lib -- --include-ignored bytecode::tests:: emitter::tests:: parser::tests:: temporal::partial_date::tests::
python3 evidence/04/replay.py "$out/debug/jsc" >"$out/replay.tsv"
"$NATIVE_JSC" evidence/04/rounding.js >"$out/round.native"
"$out/debug/jsc" evidence/04/rounding.js >"$out/round.rust"
cmp "$out/round.native" "$out/round.rust"
```

55 integration and 60 unit tests passed. Formatting and all-feature library Clippy with warnings denied passed. The 1,152 rounding lines matched byte for byte. No release measurements were made.

The six routed tests failed on the original Rust shell in language-before.log. All six completed cleanly in both shells in replay.tsv. Partial-date replay covered the 128 assigned default-mode scripts using sta.js and assert.js. 41 of 46 built-ins and 12 of 82 Intl cases completed cleanly on this branch. All 128 completed cleanly on native. Each remaining difference has its path and first dependency in the table. A matching exit can include rejection at a different validation step. The five Duration constructor dependencies need another run with the lead's integrated implementation. Standalone adapter ffe1c922 is superseded by 07 during integration.

## Bytecode

The generated schema compared byte-for-byte with the pinned DerivedSources. Its SHA-256 is c5203b98cbd69bb8768d2b4e9c440f5df5f08993ee2137dab423b56f46af5cec.

```sh
rustc --edition 2024 --extern jsc_rs="$out/debug/deps/libjsc_rs.rlib" -L dependency="$out/debug/deps" evidence/04/raw_frames.rs -o "$out/raw"
"$out/raw" >"$out/raw.tsv"
python3 evidence/04/opcodes.py "$out/raw.tsv" >"$out/opcodes.tsv"
```

opcodes.tsv records 195 schema rows. The checkpoint column counts declared steps. Individual checkpoint resumes remain unverified. The scalar probe decoded all 193 instructions at all three widths. At each width 72 returned scalar values, 92 reported unsupported, 16 threw, 7 produced non-scalar results and 6 had property errors. Raw frames lack linked tables and the full VM. These outcomes apply to the supplied operands only.

The emission and dispatch counts come from a separate disposable default-dev build during language work using six routed scripts and two width and class probes. 43 opcodes reached dispatch, 11 more were emitted, 139 were unobserved and two are width prefixes. Counts can change with later development. Dispatch alone does not establish a completed operation.

The versioned cache stores unlinked emitter output only. It requires trusted local input and caller-owned source and binding tables. Linked sites carry source-relative UTF-16 offsets, jumps and temporary expiry metadata. Full control-flow liveness remains open. To roll back a slice, revert its commit after dependent slices in reverse order. All changes are local to the branch. No unsafe code was added.
