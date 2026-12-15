# WebAssembly feature table (agent 09, tasks 09-1, 09-2 and 09-4)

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
| `v128` parameter or result | same | same | same | same between wasm functions | `TypeError` same at the call | interpreted |
| `v128` global | same | same | same | same | `.value` `TypeError` same; import checks same | interpreted |
| `v128.const` in a constant expression, extended constants | same | same, or `CompileError` same | same | same | - | n/a |
| `v128` in struct fields, arrays and exception payloads | same | same | same | same | `getArg` and `new Exception` `TypeError` same | interpreted |
| `new WebAssembly.Global({value: "v128"})` | n/a | n/a | n/a | n/a | `TypeError` same | n/a |

### Malformed bytes against the disabled proposal

`--useWasmSIMD=false` (both shells) switches SIMD off. `disabled.js` prints the
same lines in both shells with it off and with it on.

| Bytes | SIMD on | SIMD off |
|---|---|---|
| valid vector instruction, also after `unreachable` | valid | parse error `wasm-simd is not enabled` |
| lane index too large | lane index message | `wasm-simd is not enabled` |
| unknown `0xfd` opcode | `invalid extended simd op 154` | `wasm-simd is not enabled` |
| `v128` local | valid | `can't get Function local's type in group 0` |
| `v128` block type | valid | `can't get block's signature` |
| `select` annotated `v128` | valid | `select can't parse annotations` |
| `v128` parameter, result, global | valid | the type message native gives |
| `0xfd` in a constant expression | valid, or native's error | `SIMD must be enabled` |
| bad magic, truncated section, unknown type or opcode, type error | rejects | rejects, same message |

So with SIMD off, the disabled message replaces the immediate errors, and the
non-vector errors do not change.

## Other features

One program each in `../parity2_09_features/features.js`, and the native-recorded
programs of `../parity2_09_gc/`.

| Feature | Decode | Validation | Instantiation | Execution | JS crossing | Compiled entry |
|---|---|---|---|---|---|---|
| sign extension, saturating truncation, multi-value, bulk memory | same | same | same | same | i32 same | enters |
| reference types, `call`, `call_ref`, tail calls | same | same | same | same | same | enters |
| `call_ref` of the wrong type, custom page size, undefined opcodes under `0xfc`, `0xfe`, `0xfb` | same | rejects | - | - | `CompileError` same | - |
| typed references, self-referential types, recursion groups, subtypes | same | same | same | same | same | not measured |
| exceptions (`try_table`, legacy `try`, `throw`, `rethrow`, `throw_ref`, `exnref` payloads) | same | same | same | same | same | interpreted |
| `atomic.fence` | same | same | same | same | - | enters |
| atomic load, store, read-modify-write, `wait`, `notify` | same | same | same | same | `Atomics` on the same memory same | interpreted |
| `i31`, `ref.eq`, `ref.test`, `ref.cast`, `br_on_cast` | same | same, also in unreachable code | same | same | same | interpreted |
| struct and array, all `0xfb` instructions, allocating constant expressions | same | same | same | same, to the bounds below | opaque objects same | interpreted |
| wide arithmetic | same | same | same | same | - | interpreted |
| `memory.grow` | same | same | same | same | fixed buffers detach, same | enters |
| resizable buffer of a memory (`toResizableBuffer`, `resize`) | n/a | n/a | n/a | n/a | same | n/a |
| memory64, table64, multi-memory | same | same | same | same | BigInt addresses and descriptors same | per function; `parity2_09_matrix` |

`atomics.js`, `casts.js`, `dispatch.js` and the rest each say what they cover.

## By enabled flag

Every row is compared with native (`../parity2_09_features/disabled.js` and
`disabled.golden`). On is the default in both shells.

| Option | Switched off |
|---|---|
| `useWasm` | no `WebAssembly` global |
| `useWasmSIMD` | `wasm-simd is not enabled` |
| `useWasmRelaxedSIMD` | `relaxed simd instructions not supported` |
| `useWasmTailCalls` | `wasm tail calls are not enabled` |
| `useWasmWideArithmetic` | `wasm wide arithmetic is not enabled` |
| `useWasmMultiMemory` | a second memory is a `CompileError` |
| `useWasmMemory64` | `Memory64 is not enabled`, also for the JS descriptors |
| `useWasmMemoryToBufferAPIs` | no `toResizableBuffer` or `toFixedLengthBuffer` |
| `useWasmJSStringBuiltins` | the compile options are not read |
| `useJSPI` | no `Suspending` or `promising` |

Atomics, GC, typed references and exceptions have no option in the reference.

## Values and the JavaScript interface

| Item | Result |
|---|---|
| i64 (BigInt), f32, f64, `externref`, `funcref` across the boundary | same |
| struct, array, `i31`, `eq`, `any` references across the boundary | same, with the type checks |
| `WebAssembly.Tag`, `Exception`, `JSTag` | same |
| `Memory` with `shared: true`, growable shared buffers | same |
| `compileStreaming`, `instantiateStreaming` | absent in both |
| chunked decoding (`jsc_rs::wasm_stream`) | the one-shot verdict at every split |
| `Memory` with `address: "i64"` | same |
| `WebAssembly.Suspending`, `promising` | same |

The interface's other members have their own native comparisons:
`tests/wasm_*_vm.rs` (modules, instances, memories, tables, globals, imports,
functions, namespaces, async compilation).

The optional `--useWasmJSTypes=true` switch exposes type descriptors for
modules, memories, tables, globals and tags. It is off by default in both
shells. The [address tests](../parity2_09_features/addresses.js) exercise
compiled blocks around checked 64-bit operations and cross-memory copies.
Shared scalar accesses hold the backing mutex for one native word. Longer
regions and atomic operations keep their synchronized runtime paths.

## Bounds of this engine

Where native goes on, this engine throws at these, with an error script can
catch. None was raised for this work.

| Bound | Value |
|---|---|
| struct and array references live at once | 131,072 |
| elements of one array | 2,097,152 |
| pages of one memory | 256 (16 MiB) |
| the realm's buffer budget | 128 MiB across buffers, including local memory pages as allocated and shared memories at their maximum |
| nested calls from wasm into script and back | 32, then a catchable `RangeError` as native throws at its greater depth |

Instances whose exports were captured by a closure were once retained: the
engine now drops unreachable closure scopes when the buffer budget runs short
(`features.js` runs those programs).

## Controls

| Files | What they pin |
|---|---|
| `corpus.js` / `.golden` | every SIMD instruction, traps and the bytes left after them, rejected encodings |
| `locals.js` / `.golden` | `v128` locals and block types, the 50,000 local limit, type errors |
| `stages.js` / `.golden` | the SIMD probes above, stage by stage |
| `disabled.js`, `disabled.golden`, `malformed.golden` | SIMD off and on |
| `../parity2_09_features/features.js` / `.golden` | the other rows |
| `../parity2_09_features/disabled.js` / `.golden` | each option switched off |
| `../parity2_09_gc/*.js` / `.golden` | atomics, GC, exceptions, `v128`, growth, detachment, re-entry, suspended roots, memory pressure |
| `tests/parity2_09_streaming.rs`, `../parity2_09_gc/modules.hex` | the chunked decoder against the one-shot validator at every split of those programs' modules |
| `../parity2_09_matrix/matrix.js` / `.golden` | per opcode family: accepted, rejected, trapping and round-trip cases, and that compiled code ran |
| `tests/parity2_09_{simd,features,gc}.rs` | run all of the above; `--ignored` checks the goldens against `NATIVE_JSC`, which must be uncapped for `parity2_09_gc` |
| `src/interpreter/object/wasm/tier_tests.rs` | the compiled entry column |

The goldens are native output with `--useJIT=0` for `corpus.js`. Default native
output differs for relaxed truncations and relaxed lane selects, because its
optimizing tiers choose other x86 sequences; no non-relaxed line differed.
