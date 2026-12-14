# WebAssembly stage map (agent 09 checkpoint, 2026-12-14)

Native is WebKit 6468bf53 `jsc`. "Refused" means the Rust shell stops with an
engine `Unsupported` error that script cannot catch; native instantiates the
same probe module.

| Feature | Validate | Execute | v128 to or from JS | Compiled tiers |
|---|---|---|---|---|
| 256 `0xfd` instructions on operands | yes | interpreter | none can | decline (representative module) |
| `v128` local, block type, signature, global | refused | refused | refused | n/a |
| atomics (`0xfe`, load and fence probed) | refused | refused | | |
| GC types and `i31`, `ref.eq` | refused | refused | | |
| memory64, multi-memory, wide arithmetic | refused | refused | | |
| exceptions (`try_table` + `throw` probe) | yes | yes | not audited | not audited |
| tail call (`return_call` probe) | yes | instantiates | not audited | not audited |
| `WebAssembly.Suspending`, `promising` | | refused on property access | | |
| `compileStreaming`, `instantiateStreaming` | | absent in both shells | | |

Not audited at this checkpoint: memory growth and buffer detachment, import
reentry, suspended roots, JS/Wasm crossing and kernel timing, B3 lowering, spec
and JSC Wasm suites.

## SIMD evidence

`corpus.js` / `corpus.golden`: every instruction over fixed operand vectors,
lane instructions at the first, middle and last lane, vector loads and stores at
and past the end of memory (including the bytes left after a trap), and the
rejected encodings with their messages.

The golden is native output with `--useJIT=0`. Default native output differs
for relaxed truncations and relaxed lane selects, because its optimizing tiers
choose other x86 sequences; no non-relaxed line differed.
