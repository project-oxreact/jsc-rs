# WebAssembly feature table (agent 09, task 09-1)

Native is WebKit 6468bf53 `jsc`.

- **same**: the Rust engine gives native's answer at this stage.
- **refused**: an engine `Unsupported` error that script cannot catch. It ends
  the script, so later stages are not reached (`-`).
- **rejects**: both engines throw the same `CompileError`.

Decoding and validation are one pass in both engines. "Decode" is native's
"doesn't parse" class, "Validation" its "doesn't validate" class.

**Compiled entry** is what a hot loop holding the instructions does in an
instance made by `new WebAssembly.Instance`, read from the engine's counters:

- **enters**: with `wasm-b3` and `baseline-jit` the loop is entered in compiled
  code (`osr_entries` and `native_backedges` are not zero).
- **interpreted**: the tier rejects the function and both counters stay zero.
- The default build has neither feature and only interprets.

It was measured for functions of type `[i32] -> [i32]`
(`src/interpreter/object/wasm/tier_tests.rs`). The Rust shell's flags do not
enable Wasm tiers, the Cargo features do. Native's compiled entry was not
measured.

## SIMD

| Feature | Decode | Validation | Instantiation | Execution | JS crossing | Compiled entry |
|---|---|---|---|---|---|---|
| `extract_lane`, `replace_lane` | same | same | same | same | i32 same | interpreted |
| `i32x4.add` | same | same | same | same | i32 same | interpreted |
| `v128.load`, `v128.store`, past the end | same | same | same | same, `RuntimeError` | i32 same | interpreted |
| every `0xfd` instruction over fixed operands (`corpus.js`) | same | same | same | same | i32, i64 and float same | not measured per instruction |
| relaxed SIMD | same | same | same | same | i32 same | interpreted |
| `v128` local | same | same | same | same | i32 same | interpreted |
| `v128` block type, value produced (`block`, `loop`, `if`, `try`, `try_table`, `br`, `br_if`, `br_table`) | same | same | same | same | i32 same | interpreted: a value needs a vector instruction |
| `v128` block type, never entered | same | same | same | same | i32 same | enters |
| lane index 4 or 16, `load_lane` index 4 | rejects | - | - | - | `CompileError` same | - |
| shuffle index 32 (empty message) | rejects | - | - | - | `CompileError` same | - |
| load alignment exponent 5 | same | rejects | - | - | `CompileError` same | - |
| `v128.const` cut short, opcode 154 | rejects | - | - | - | `CompileError` same | - |
| `i32x4.add` with one operand | rejects (native reports it as a parse error) | - | - | - | `CompileError` same | - |
| `v128` parameter or result | refused | - | - | - | refused; native throws `TypeError` at the call | - |
| `v128` global | refused | - | - | - | refused; native throws `TypeError` on `.value` | - |
| `v128.const` in a constant expression | refused | - | - | - | refused; native compiles a `v128` global, rejects the other uses | - |
| `new WebAssembly.Global({value: "v128"})` | n/a | n/a | n/a | n/a | `TypeError` same | n/a |

### Malformed bytes against the disabled proposal

`--useWasmSIMD=false` (both shells) switches SIMD off. `disabled.js` prints the
same lines in both shells with it off, and with it on up to the first refused
row.

| Bytes | SIMD on | SIMD off |
|---|---|---|
| valid vector instruction, also after `unreachable` | valid | parse error `wasm-simd is not enabled` |
| lane index too large | lane index message | `wasm-simd is not enabled` |
| unknown `0xfd` opcode | `invalid extended simd op 154` | `wasm-simd is not enabled` |
| `v128` local | valid | `can't get Function local's type in group 0` |
| `v128` block type | valid | `can't get block's signature` |
| `select` annotated `v128` | valid | `select can't parse annotations` |
| `v128` parameter, result, global | refused (native: valid) | the type message native gives |
| `0xfd` in a constant expression | refused (native: valid, or an error) | `SIMD must be enabled` |
| bad magic, truncated section, unknown type or opcode, type error | rejects | rejects, same message |

So with SIMD off, the disabled message replaces the immediate errors, and the
non-vector errors do not change.

## Other features

One program each in `../parity2_09_features/features.js`.

| Feature | Decode | Validation | Instantiation | Execution | JS crossing | Compiled entry |
|---|---|---|---|---|---|---|
| sign extension | same | same | same | same | i32 same | enters |
| saturating truncation | same | same | same | same | i32 same | enters |
| multi-value block | same | same | same | same | i32 same | enters |
| bulk memory (`memory.fill`) | same | same | same | same | i32 same | enters |
| reference types (`ref.null`, `ref.is_null`) | same | same | same | same | i32 same | enters |
| `call`, `call_ref` | same | same | same | same | i32 same | enters |
| self-referential function type, `(ref null t)` global | refused | - | - | - | refused | - |
| `call_ref` of the wrong type | same | rejects | - | - | `CompileError` same | - |
| tail call (`return_call`) | same | same | same | same | i32 same | enters |
| exceptions (`try_table`, legacy `try`, `throw`) | same | same | same | same | i32 same | interpreted |
| custom page size flag | rejects | - | - | - | `CompileError` same | - |
| undefined `0xfc` opcode | rejects | - | - | - | `CompileError` same | - |
| atomics (fence, load, add on shared memory) | refused | - | - | - | refused | - |
| undefined atomic or GC opcode | refused (native rejects) | - | - | - | refused | - |
| GC (`i31`, `ref.eq`, struct, array) | refused | - | - | - | refused | - |
| memory64, table64, multi-memory | refused | - | - | - | refused | - |
| wide arithmetic, extended const | refused | - | - | - | refused | - |

Native runs the atomics, GC, 64-bit, multi-memory, wide arithmetic and extended
const rows by default, so those refusals are missing features, not disabled
proposals. The refusal does not tell malformed bytes under the `0xfe` and
`0xfb` prefixes from valid ones.

## Values and the JavaScript interface

| Item | Result |
|---|---|
| i64 (BigInt), f32, f64, `externref`, `funcref` across the boundary | same |
| `WebAssembly.Tag`, `Exception`, `JSTag` | same |
| `Memory` with `shared: true` | same |
| `compileStreaming`, `instantiateStreaming` | absent in both |
| `Memory` with `address: "i64"` | refused |
| `WebAssembly.Suspending`, `promising` | refused on access |

The interface's other members have their own native comparisons:
`tests/wasm_*_vm.rs` (modules, instances, memories, tables, globals, imports,
functions, namespaces, async compilation).

## Bounds of this engine

A memory with no declared maximum reserves 16 MiB of the realm's 128 MiB buffer
budget, so only a few such instances can be live at once. Instances that are
garbage are reclaimed when the budget runs out, but not one whose export was
captured by a closure: `features.js` runs twelve of those in turn, and this
engine refuses where native prints 12. The retention is in the engine's scopes
and collector and was not changed here.

## Controls

| Files | What they pin |
|---|---|
| `corpus.js` / `.golden` | every instruction, traps and the bytes left after them, rejected encodings |
| `locals.js` / `.golden` | `v128` locals and block types, the 50,000 local limit, type errors |
| `stages.js` / `.golden` | the SIMD probes above, stage by stage |
| `disabled.js`, `disabled.golden`, `malformed.golden` | SIMD off and on |
| `../parity2_09_features/features.js` / `.golden` | the other rows, and which are refused |
| `tests/parity2_09_simd.rs`, `tests/parity2_09_features.rs` | run all of the above; `--ignored` checks the goldens against `NATIVE_JSC` |
| `src/interpreter/object/wasm/tier_tests.rs` | the compiled entry column |

The goldens are native output with `--useJIT=0` for `corpus.js`. Default native
output differs for relaxed truncations and relaxed lane selects, because its
optimizing tiers choose other x86 sequences; no non-relaxed line differed.
