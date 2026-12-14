// SPDX-License-Identifier: BSD-3-Clause
// The paired workloads of the compiled WebAssembly tier, one per `//==` chunk
// in three groups: `js_to_wasm/`, `wasm_to_js/` and `kernel/`. A run is
// `../parity2_09_gc/asm.js`, the text above the first marker and one chunk,
// after an optional `globalThis.SCALE`. Each chunk prints a checksum.
const N = count => Math.max(64, Math.floor(count * (globalThis.SCALE || 1)));
const get = i => [0x20, i], set = i => [0x21, i], tee = i => [0x22, i];
const i32 = v => [0x41, ...sleb(v)];
// `for (i = 0; i < limit; ++i) body`, with `i` and `limit` local indices.
const loop = (i, limit, body) => [0x03, 0x40, ...body, ...get(i), ...i32(1), 0x6a, ...tee(i), ...get(limit), 0x49, 0x0d, 0, 0x0b];
const imported = (name, type) => ({ kind: 0, name, desc: [type] });
//== js_to_wasm/i32_add
const x = inst({ types: [FT([I32, I32], [I32])], funcs: [{ type: 0, name: "f", body: [...get(0), ...get(1), 0x6a] }] });
let a = 0;
for (let i = 0, n = N(1000000); i < n; ++i) a = x.f(a, i);
print(a);
//== js_to_wasm/no_arguments
const x = inst({ types: [FT([], [I32])], funcs: [{ type: 0, name: "f", body: i32(7) }] });
let a = 0;
for (let i = 0, n = N(1000000); i < n; ++i) a = (a + x.f()) | 0;
print(a);
//== js_to_wasm/f64_mul
const x = inst({ types: [FT([F64, F64], [F64])], funcs: [{ type: 0, name: "f", body: [...get(0), ...get(1), 0xa2] }] });
let a = 0;
for (let i = 0, n = N(1000000); i < n; ++i) a += x.f(i, 0.5);
print(a);
//== js_to_wasm/i64_add
const x = inst({ types: [FT([I64, I64], [I64])], funcs: [{ type: 0, name: "f", body: [...get(0), ...get(1), 0x7c] }] });
let a = 0n;
for (let i = 0, n = N(200000); i < n; ++i) a = x.f(a, BigInt(i));
print(a);
//== wasm_to_js/i32_add
const x = inst({
    types: [FT([I32, I32], [I32]), FT([I32], [I32])],
    imports: [imported("g", 0)],
    funcs: [{ type: 1, name: "f", locals: [[2, I32]], body: [
        ...loop(1, 0, [...get(2), ...get(1), 0x10, 0, ...set(2)]), ...get(2)] }],
}, { m: { g: (a, b) => (a + b) | 0 } });
print(x.f(N(1000000)));
//== wasm_to_js/no_arguments
let calls = 0;
const x = inst({
    types: [FT([], []), FT([I32], [])],
    imports: [imported("g", 0)],
    funcs: [{ type: 1, name: "f", locals: [[1, I32]], body: loop(1, 0, [0x10, 0]) }],
}, { m: { g: () => { calls++; } } });
x.f(N(1000000));
print(calls);
//== wasm_to_js/math_sqrt
const x = inst({
    types: [FT([F64], [F64]), FT([I32], [F64])],
    imports: [imported("g", 0)],
    funcs: [{ type: 1, name: "f", locals: [[1, I32], [1, F64]], body: [
        ...loop(1, 0, [...get(2), ...get(1), 0xb8, 0x10, 0, 0xa0, ...set(2)]), ...get(2)] }],
}, { m: { g: Math.sqrt } });
print(x.f(N(1000000)));
//== kernel/i32_loop
const x = inst({ types: [FT([I32], [I32])], funcs: [{ type: 0, name: "f", locals: [[2, I32]], body: [
    ...loop(1, 0, [...get(2), ...get(1), ...get(1), 0x6c, ...get(1), 0x73, 0x6a, ...set(2)]), ...get(2)] }] });
print(x.f(N(20000000)));
//== kernel/i64_xorshift
const shift = (op, by) => [...get(2), 0x42, by, op, ...get(2), 0x85, ...set(2)];
const x = inst({ types: [FT([I32], [I32])], funcs: [{ type: 0, name: "f", locals: [[1, I32], [1, I64]], body: [
    0x42, 1, ...set(2),
    ...loop(1, 0, [...shift(0x86, 13), ...shift(0x88, 7), ...shift(0x86, 17)]),
    ...get(2), 0xa7] }] });
print(x.f(N(5000000)));
//== kernel/f64_series
const f64 = v => [0x44, ...new Uint8Array(new Float64Array([v]).buffer)];
const x = inst({ types: [FT([I32], [F64])], funcs: [{ type: 0, name: "f", locals: [[1, I32], [2, F64]], body: [
    ...loop(1, 0, [
        ...get(1), 0xb8, ...f64(1), 0xa0, ...set(3),
        ...get(2), ...f64(1), ...get(3), 0x9f, 0xa3, 0xa0, ...set(2)]),
    ...get(2)] }] });
print(x.f(N(5000000)));
//== kernel/memory_sum
// Writes each word of a page, then adds them all, over and over.
const x = inst({ types: [FT([I32], [I32])], memory: [[0, 1]], funcs: [{ type: 0, name: "f", locals: [[4, I32]], body: [
    ...i32(16384), ...set(4),
    ...loop(1, 0, [
        ...i32(0), ...set(2),
        ...loop(2, 4, [...get(2), ...i32(2), 0x74, ...get(1), ...get(2), 0x6a, 0x36, 2, 0]),
        ...i32(0), ...set(2),
        ...loop(2, 4, [...get(3), ...get(2), ...i32(2), 0x74, 0x28, 2, 0, 0x6a, ...set(3)])]),
    ...get(3)] }] });
print(x.f(N(300)));
//== kernel/calls_fib
const x = inst({ types: [FT([I32], [I32])], funcs: [{ type: 0, name: "f", body: [
    ...get(0), ...i32(2), 0x49, 0x04, I32, ...get(0), 0x05,
    ...get(0), ...i32(1), 0x6b, 0x10, 0, ...get(0), ...i32(2), 0x6b, 0x10, 0, 0x6a, 0x0b] }] });
let a = 0;
for (let i = 0, n = N(8); i < 8; ++i) a = (a + x.f(n >= 8 ? 24 : 12)) | 0;
print(a);
//== kernel/call_indirect
const x = inst({
    types: [FT([I32], [I32])],
    tables: [[0x70, 0, 2]],
    elements: [[0, 0x41, 0, 0x0b, 2, 0, 1]],
    funcs: [
        { type: 0, body: [...get(0), ...i32(3), 0x6a] },
        { type: 0, body: [...get(0), ...i32(5), 0x73] },
        { type: 0, name: "f", locals: [[2, I32]], body: [
            ...loop(1, 0, [...get(2), ...get(1), ...i32(1), 0x71, 0x11, 0, 0, ...set(2)]), ...get(2)] },
    ],
});
print(x.f(N(2000000)));
//== kernel/many_locals
// Twenty-four locals, each feeding the next: more than the block ABI of the
// first compiled tier could carry.
const step = k => [...get(2 + k), ...get(2 + (k + 23) % 24), 0x6a, ...get(1), 0x73, ...set(2 + k)];
const x = inst({ types: [FT([I32], [I32])], funcs: [{ type: 0, name: "f", locals: [[25, I32]], body: [
    ...loop(1, 0, Array.from({ length: 24 }, (_, k) => step(k)).flat()),
    ...Array.from({ length: 23 }, (_, k) => [...get(2 + k)]).flat(), ...get(25),
    ...Array(23).fill(0x73)] }] });
print(x.f(N(1000000)));
//== kernel/struct_field
const x = inst({ types: [STRUCT([[I32, 1]]), FT([I32], [I32])], funcs: [{ type: 1, name: "f",
    locals: [[1, I32], [1, 0x63, 0]], body: [
    ...i32(0), 0xfb, 0, 0, ...set(2),
    ...loop(1, 0, [...get(2), ...get(2), 0xfb, 2, 0, 0, ...get(1), 0x6a, 0xfb, 5, 0, 0]),
    ...get(2), 0xfb, 2, 0, 0] }] });
print(x.f(N(2000000)));
//== kernel/v128_add
const x = inst({ types: [FT([I32], [I32])], funcs: [{ type: 0, name: "f", locals: [[1, I32], [1, V128]], body: [
    ...loop(1, 0, [...get(2), ...get(1), 0xfd, 0x11, 0xfd, 0xae, 1, ...set(2)]),
    ...get(2), 0xfd, 0x1b, 3] }] });
print(x.f(N(2000000)));
//== kernel/atomic_add
const x = inst({ types: [FT([I32], [I32])], memory: [[0, 1]], funcs: [{ type: 0, name: "f", locals: [[1, I32]], body: [
    ...loop(1, 0, [...i32(0), ...get(1), 0xfe, 0x1e, 2, 0, 0x1a]),
    ...i32(0), 0xfe, 0x10, 2, 0] }] });
print(x.f(N(2000000)));
