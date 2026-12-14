## Notes for the red list

- `tests/ftl/double_cli.rs` is not compiled: `tests/ftl.rs` declares only
  `mod abi`, `doubles`, `host`, `live`, `osr`, `polling` and `versions`. The
  five ignored tests in `tests/ftl/double_cli.rs` never reach the test binary
  and still need both `NATIVE_JSC` and `RUST_SHELL`. Owner 10.
- `tests/check_module_syntax.rs` native comparisons need a bounded
  `NATIVE_JSC`; the pinned forms additionally need a matching `WEBKIT_SOURCE`.
- The conversion tests' `refused` checks (`addition`, `arithmetic`, `bitwise`,
  `equality`, `relational`, `unary`) need `NATIVE_JSC` and `WEBKIT_RELEASE`
  and are run with `-- --ignored refused`. The six Proxy expressions are
  recorded in `proxy-native.jsonl` for agent 05.
- C ABI and embedding comparisons need `WEBKIT_RELEASE` private headers,
  `libJavaScriptCore`, `cc` and a timeout; they do not use the JS gate.
- OxReact comparisons need `OXREACT_SOURCE`, Node and installed dependencies.
- Timing and profiling entries are measurements, not parity checks, and stay
  out of the gate.
- Test262 screens need `WEBKIT_SOURCE`, PyYAML and a per-case timeout; they
  are triage, not the eleven-case gate.

## Known red gate cases

| case | native | Rust | owner |
| --- | --- | --- | --- |
| `computed` | `1 5` | `1 NaN` | 04 |
| `key_order` | `key`, `rhs`, `5` | `rhs`, `key`, `NaN` | 04 |
| `caller` | `TypeError` | engine `Unsupported` | 05 |
| `let` | `1` | SyntaxError | 04 |
| `names` | Temporal and Intl constructors | all but `Intl` undefined | 06 |
| `zip` | `function` | engine `Unsupported` | 05 |
| `wasm_simd` | `true` | engine `Unsupported` | 09 |

Green today: `key_reads`, `wasm_empty`, `hot`, `proxy`.

## live.c

Native reaches `33`, identity `1`, `77`, `host() -> 42` and a callable script
function. The candidate context keeps script bindings but snapshots the C-side
global object, so `globalThis.viaC`, `this.viaC`, identity, `obj.n`, `host()`
and the returned function differ. Owner 02/03; the gate records the diff and
does not waive it.
