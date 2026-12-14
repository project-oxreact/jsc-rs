// Every 0xfd instruction over a fixed set of operand vectors, the traps of the
// vector memory accesses and the rejected encodings. One line per case; the
// values of an instruction are folded into one FNV-1a hash. Define VERBOSE to
// print every value too, and ONLY, a RegExp, to select cases by name.
var verbose = typeof VERBOSE !== "undefined";

function leb(n) {
    const out = [];
    do {
        let byte = n % 128;
        n = Math.floor(n / 128);
        out.push(n ? byte | 128 : byte);
    } while (n);
    return out;
}
function section(id, body) { return [id, ...leb(body.length), ...body]; }
// One exported function of type (i32) -> () over one page of memory.
function module(body, options) {
    options = options || {};
    const code = [0, ...body, 0x0b];
    return new Uint8Array([
        0, 97, 115, 109, 1, 0, 0, 0,
        ...section(1, [1, 0x60, 1, 0x7f, 0]),
        ...section(3, [1, 0]),
        ...(options.nomemory ? [] : section(5, [1, 1, 1, 1])),
        ...section(7, [2, 1, 102, 0, 0, ...(options.nomemory ? [1, 103, 0, 0] : [1, 109, 2, 0])]),
        ...section(10, [1, ...leb(code.length), ...code]),
    ]);
}

// Signed LEB of a small non-negative number.
function sleb(n) {
    const out = [];
    for (;;) {
        const byte = n % 128;
        n = Math.floor(n / 128);
        if (n === 0 && byte < 64) { out.push(byte); return out; }
        out.push(byte | 128);
    }
}
const at = n => [0x41, ...sleb(n)];
const simd = (op, ...rest) => [0xfd, ...leb(op), ...rest];
const load = address => [...at(address), ...simd(0x00, 4, 0)];
const A = 0, B = 16, C = 32, OUT = 48;

function f32x4(...bits) { const v = new Uint32Array(bits.map(x => x >>> 0)); return new Uint8Array(v.buffer); }
function floats32(...values) { return new Uint8Array(new Float32Array(values).buffer); }
function floats64(...values) { return new Uint8Array(new Float64Array(values).buffer); }
function f64x2(a, b, c, d) { return f32x4(a, b, c, d); }
let seed = 0x9e3779b9;
function random() {
    const v = new Uint8Array(16);
    for (let i = 0; i < 16; ++i) {
        seed = (Math.imul(seed, 1664525) + 1013904223) | 0;
        v[i] = seed >>> 24;
    }
    return v;
}
const bytes = (...x) => new Uint8Array(x);
const vectors = [
    bytes(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
    bytes(255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255),
    bytes(0, 1, 127, 128, 129, 254, 255, 16, 15, 17, 31, 32, 100, 156, 200, 3),
    bytes(0, 128, 0, 128, 255, 127, 255, 127, 1, 0, 255, 255, 0, 64, 0, 192),
    bytes(0, 0, 0, 128, 255, 255, 255, 127, 0, 0, 0, 0, 0, 0, 0, 128),
    f32x4(0x7fc00001, 0xffa00002, 0x80000000, 0x00000000),
    f32x4(0x00000000, 0x80000000, 0xffc00003, 0x7f800001),
    floats32(Infinity, -Infinity, 1.5, -2.5),
    floats32(-Infinity, -Infinity, -0.5, 0.5),
    floats32(2147483648, -2147483904, 4294967296, -1),
    f32x4(0x00000001, 0x7f7fffff, 0x4f7fffff, 0xcf000000),
    floats32(2.5, -1.5, 3.5000002, -0.9999999),
    floats64(NaN, -0),
    f64x2(1, 0x7ff00000, 2, 0xfff80000),
    floats64(Infinity, -Infinity),
    floats64(2147483647.9, -2147483648.9),
    floats64(4294967295.5, -0.9),
    floats64(2.5, -3.5),
    floats64(1e300, 5e-324),
    floats64(1.7976931348623157e308, -1.0000000000000002),
    random(), random(), random(), random(), random(), random(),
];

let memory;
let hash;
let dump;
function start() { hash = 0x811c9dc5; dump = []; }
function mix(byte) { hash = Math.imul(hash ^ byte, 0x01000193) >>> 0; }
const digits = Array.from({ length: 256 }, (_, x) => (x < 16 ? "0" : "") + x.toString(16));
function hex(view) { let s = ""; for (let i = 0; i < view.length; ++i) s += digits[view[i]]; return s; }
// Folds an outcome and then raw bytes into the case's hash.
function note(text, view, other) {
    if (verbose)
        dump.push(text + (view ? hex(view) : "") + (other ? hex(other) : ""));
    for (let i = 0; i < text.length; ++i)
        mix(text.charCodeAt(i));
    if (view) {
        for (let i = 0; i < view.length; ++i)
            mix(view[i]);
    }
    if (other) {
        for (let i = 0; i < other.length; ++i)
            mix(other[i]);
    }
}
function finish(name) { print(name + " " + hash.toString(16) + (verbose ? " " + dump.join(" ") : "")); }

function instance(body, options) {
    return new WebAssembly.Instance(new WebAssembly.Module(module(body, options))).exports;
}
// Calls `f` with the three operand vectors in place and returns the result.
function call(exports, a, b, c, argument) {
    const view = new Uint8Array(exports.m.buffer);
    view.fill(0, 0, 80);
    view.set(a, A);
    view.set(b, B);
    view.set(c, C);
    exports.f(argument | 0);
    return view.subarray(OUT, OUT + 16);
}
const count = vectors.length;
const triples = [];
for (let i = 0; i < count; ++i) {
    for (const step of [0, 1, 7])
        triples.push([vectors[i], vectors[(i + step) % count], vectors[(i + step + 3) % count]]);
}
// Ordered pairs among the float specials, where operand order matters: only
// the instructions that compute on floats take them.
const floatTriples = triples.slice();
for (let i = 5; i < 20; ++i) {
    for (let j = 5; j < 20; ++j)
        floatTriples.push([vectors[i], vectors[j], vectors[(i + j) % count]]);
}
function takesFloats(op) {
    return (op >= 0x41 && op <= 0x4c) || (op >= 0x5e && op <= 0x5f) || (op >= 0x67 && op <= 0x6a) ||
        (op >= 0x74 && op <= 0x75) || op === 0x7a || op === 0x94 || (op >= 0xe0 && op <= 0x110);
}

function hexOp(op) { return "0x" + op.toString(16); }
function run(name, body, op) {
    if (typeof ONLY !== "undefined" && !ONLY.test(name))
        return;
    start();
    try {
        const exports = instance(body);
        for (const [a, b, c] of takesFloats(op) ? floatTriples : triples)
            note("", call(exports, a, b, c));
    } catch (e) {
        note("error " + e);
        print(name + " " + e);
    }
    finish(name);
}
const range = (from, to) => Array.from({ length: to - from + 1 }, (_, i) => from + i);

const unary = [0x4d, 0x5e, 0x5f, 0x60, 0x61, 0x62, ...range(0x67, 0x6a), 0x74, 0x75, 0x7a, ...range(0x7c, 0x81),
    ...range(0x87, 0x8a), 0x94, 0xa0, 0xa1, ...range(0xa7, 0xaa), 0xc0, 0xc1, ...range(0xc7, 0xca), 0xe0, 0xe1,
    0xe3, 0xec, 0xed, 0xef, ...range(0xf8, 0xff), ...range(0x101, 0x104)];
for (const op of unary)
    run("unary " + hexOp(op), [...at(OUT), ...load(A), ...simd(op), ...simd(0x0b, 4, 0)], op);

const binary = [0x0e, ...range(0x23, 0x4c), ...range(0x4e, 0x51), 0x65, 0x66, ...range(0x6e, 0x73),
    ...range(0x76, 0x79), 0x7b, 0x82, 0x85, 0x86, ...range(0x8e, 0x93), ...range(0x95, 0x99), ...range(0x9b, 0x9f),
    0xae, 0xb1, ...range(0xb5, 0xba), ...range(0xbc, 0xbf), 0xce, 0xd1, ...range(0xd5, 0xdf), ...range(0xe4, 0xeb),
    ...range(0xf0, 0xf7), 0x100, ...range(0x10d, 0x112)];
for (const op of binary)
    run("binary " + hexOp(op), [...at(OUT), ...load(A), ...load(B), ...simd(op), ...simd(0x0b, 4, 0)], op);

for (const op of [0x52, ...range(0x105, 0x10c), 0x113])
    run("ternary " + hexOp(op), [...at(OUT), ...load(A), ...load(B), ...load(C), ...simd(op), ...simd(0x0b, 4, 0)], op);

for (const op of [0x53, 0x63, 0x64, 0x83, 0x84, 0xa3, 0xa4, 0xc3, 0xc4])
    run("test " + hexOp(op), [...at(OUT), ...load(A), ...simd(op), 0x36, 2, 0]);

for (const op of [...range(0x6b, 0x6d), ...range(0x8b, 0x8d), ...range(0xab, 0xad), ...range(0xcb, 0xcd)]) {
    start();
    const exports = instance([...at(OUT), ...load(A), 0x20, 0, ...simd(op), ...simd(0x0b, 4, 0)]);
    for (const a of vectors) {
        for (const shift of [0, 1, 7, 8, 9, 15, 16, 31, 32, 33, 63, 64, 65, -1, 1000])
            note("", call(exports, a, a, a, shift));
    }
    finish("shift " + hexOp(op));
}

// splat: load the scalar, splat, store.
const scalarLoad = { 0x0f: 0x28, 0x10: 0x28, 0x11: 0x28, 0x12: 0x29, 0x13: 0x2a, 0x14: 0x2b };
for (const op of range(0x0f, 0x14))
    run("splat " + hexOp(op), [...at(OUT), ...at(A), scalarLoad[op], 0, 0, ...simd(op), ...simd(0x0b, 4, 0)]);

// extract_lane stores the scalar; replace_lane takes it from the second vector.
const extracts = [[0x15, 16, 0x36], [0x16, 16, 0x36], [0x18, 8, 0x36], [0x19, 8, 0x36], [0x1b, 4, 0x36],
    [0x1d, 2, 0x37], [0x1f, 4, 0x38], [0x21, 2, 0x39]];
for (const [op, lanes, store] of extracts) {
    for (const lane of new Set([0, lanes >> 1, lanes - 1]))
        run("extract " + hexOp(op) + " " + lane, [...at(OUT), ...load(A), ...simd(op, lane), store, 0, 0]);
}
const replaces = [[0x17, 16, 0x28], [0x1a, 8, 0x28], [0x1c, 4, 0x28], [0x1e, 2, 0x29], [0x20, 4, 0x2a], [0x22, 2, 0x2b]];
for (const [op, lanes, scalar] of replaces) {
    for (const lane of new Set([0, lanes >> 1, lanes - 1]))
        run("replace " + hexOp(op) + " " + lane,
            [...at(OUT), ...load(A), ...at(B), scalar, 0, 0, ...simd(op, lane), ...simd(0x0b, 4, 0)]);
}

for (let pattern = 0; pattern < 8; ++pattern) {
    const lanes = Array.from(random(), x => pattern === 0 ? x % 16 : pattern === 1 ? 31 - (x % 16) : x % 32);
    run("shuffle " + pattern, [...at(OUT), ...load(A), ...load(B), ...simd(0x0d, ...lanes), ...simd(0x0b, 4, 0)]);
}

// The vector constant, select and drop between lane instructions.
run("const", [...at(OUT), ...simd(0x0c, ...range(1, 16)), ...load(A), ...simd(0x6e), ...simd(0x0b, 4, 0)]);
run("select", [...at(OUT), ...load(A), ...load(B), ...at(A), 0x2d, 0, 0, ...at(1), 0x71, 0x1b, ...simd(0x0b, 4, 0)]);
run("typed select", [...at(OUT), ...load(A), ...load(B), ...at(1), 0x1c, 1, 0x7b, ...simd(0x0b, 4, 0)]);
run("drop", [...at(OUT), ...load(B), ...load(A), 0x1a, ...simd(0x0b, 4, 0)]);
// Vectors below and above nested blocks, and a branch that unwinds past them.
run("blocks", [...at(OUT), ...load(A), 0x02, 0x40, ...load(B), ...load(C), ...simd(0xae), 0x0c, 0, 0x0b,
    0x02, 0x7f, ...load(B), ...simd(0x1b, 1), 0x0b, ...simd(0x11), ...simd(0x51), ...simd(0x0b, 4, 0)]);
run("loop", [...at(OUT), ...load(A), 0x03, 0x40, ...at(OUT), ...at(OUT), ...simd(0x00, 4, 0), ...load(B),
    ...simd(0xae), ...simd(0x0b, 4, 0), ...at(C), ...at(C), 0x2d, 0, 0, ...at(1), 0x6b, 0x3a, 0, 0,
    ...at(C), 0x2d, 0, 0, ...at(7), 0x71, 0x0d, 0, 0x0b, ...at(OUT), ...simd(0x00, 4, 0), ...simd(0x51),
    ...simd(0x0b, 4, 0)]);

// Memory accesses at and past the end of the one page, with and without an
// offset, and the bytes a failed store leaves behind.
function addresses(size) {
    return [0, 3, 65536 - size, 65536 - size + 1, 65536, -1, 0x7fffffff];
}
function accesses(name, size, make, offsets) {
    if (typeof ONLY !== "undefined" && !ONLY.test(name))
        return;
    for (const offset of offsets || [0, 5, 65536 - size]) {
        start();
        const exports = instance(make(offset));
        for (const address of addresses(size)) {
            const view = new Uint8Array(exports.m.buffer);
            view.fill(0);
            for (let i = 0; i < 24; ++i) {
                view[i] = 160 + i;
                view[65535 - i] = 1 + i;
            }
            view.set(vectors[2], 40);
            let outcome;
            try {
                exports.f(address);
                outcome = "ok";
            } catch (e) {
                outcome = e.constructor.name + ": " + e.message;
            }
            note(outcome + " ", view.subarray(0, 56), view.subarray(65536 - 20));
        }
        finish(name + " offset " + offset);
    }
}
const offsetBytes = leb;
const sizes = { 0x00: 16, 0x01: 8, 0x02: 8, 0x03: 8, 0x04: 8, 0x05: 8, 0x06: 8, 0x07: 1, 0x08: 2, 0x09: 4, 0x0a: 8, 0x5c: 4, 0x5d: 8 };
for (const op of Object.keys(sizes).map(Number).sort((a, b) => a - b)) {
    accesses("load " + hexOp(op), sizes[op],
        offset => [...at(OUT), 0x20, 0, ...simd(op, 0, ...offsetBytes(offset)), ...simd(0x0b, 0, 0)]);
}
accesses("store 0xb", 16, offset => [0x20, 0, ...at(40), ...simd(0x00, 0, 0), ...simd(0x0b, 0, ...offsetBytes(offset))]);
for (let log2 = 0; log2 < 4; ++log2) {
    const size = 1 << log2;
    for (const lane of new Set([0, 16 / size - 1])) {
        accesses("load_lane " + size + " " + lane, size,
            offset => [...at(OUT), 0x20, 0, ...at(40), ...simd(0x00, 0, 0), ...simd(0x54 + log2, 0, ...offsetBytes(offset), lane),
                ...simd(0x0b, 0, 0)]);
        accesses("store_lane " + size + " " + lane, size,
            offset => [0x20, 0, ...at(40), ...simd(0x00, 0, 0), ...simd(0x58 + log2, 0, ...offsetBytes(offset), lane)]);
    }
}
// A memarg that names memory 0 explicitly, for scalar and vector accesses.
run("memory index scalar", [...at(OUT), ...at(A), 0x29, 0x43, 0, 1, 0x37, 0x40, 0, 8]);
run("memory index vector", [...at(OUT), ...at(A), ...simd(0x00, 0x44, 0, 1), ...simd(0x0b, 0x44, 0, 0)]);

// Rejected modules: the message says which check failed and where.
function reject(name, body, options) {
    let outcome;
    try {
        new WebAssembly.Module(module(body, options));
        outcome = "accepted";
    } catch (e) {
        outcome = e.constructor.name + ": " + e.message;
    }
    print("reject " + name + " | " + outcome + " | " + WebAssembly.validate(module(body, options)));
}
const v = simd(0x0c, ...range(0, 15));
const i = at(0);
const l = [0x42, 0];
const f = [0x43, 0, 0, 0, 0];
const d = [0x44, 0, 0, 0, 0, 0, 0, 0, 0];
for (const op of [0x9a, 0xa2, 0xaf, 0xbb, 0xc2, 0xcf, 0xd2, 0xe2, 0xee, 0x114, 0x1ff, 0x200, 0x10000])
    reject("opcode " + hexOp(op), simd(op));
reject("truncated prefix", [0xfd]);
reject("truncated const", [0xfd, 0x0c, 1, 2, 3]);
reject("truncated shuffle", [...v, ...v, 0xfd, 0x0d, 1, 2, 3]);
for (const lane of [32, 33, 255]) {
    const lanes = range(0, 14).concat(lane);
    reject("shuffle lane " + lane, [...v, ...v, ...simd(0x0d, ...lanes), 0x1a]);
    reject("shuffle lane unreachable " + lane, [0x00, ...simd(0x0d, ...lanes)]);
}
for (const [op, lanes] of [...extracts, ...replaces]) {
    reject("lane " + hexOp(op), [...v, ...simd(op, lanes), 0x1a]);
    reject("lane unreachable " + hexOp(op), [0x00, ...simd(op, lanes)]);
}
for (let log2 = 0; log2 < 4; ++log2) {
    reject("load lane index " + log2, [...i, ...v, ...simd(0x54 + log2, 0, 0, 16 >> log2), 0x1a]);
    reject("store lane index " + log2, [...i, ...v, ...simd(0x58 + log2, 0, 0, 16 >> log2)]);
    reject("lane index missing " + log2, [...i, ...v, ...simd(0x58 + log2, 0, 0)]);
}
for (const op of Object.keys(sizes).map(Number)) {
    const max = Math.log2(sizes[op]);
    reject("alignment " + hexOp(op), [...i, ...simd(op, max + 1, 0), 0x1a]);
    reject("no memory " + hexOp(op), [...i, ...simd(op, 0, 0), 0x1a], { nomemory: true });
}
reject("alignment store", [...i, ...v, ...simd(0x0b, 5, 0)]);
reject("alignment unreachable", [0x00, ...simd(0x00, 5, 0)]);
reject("alignment load lane", [...i, ...v, ...simd(0x55, 2, 0, 0), 0x1a]);
reject("alignment immediate", [...i, ...simd(0x00, 0x80, 1, 0), 0x1a]);
reject("alignment truncated", [...i, ...simd(0x00)]);
reject("memory index", [...i, ...simd(0x00, 0x40, 1, 0), 0x1a]);
reject("offset too large", [...i, ...simd(0x00, 0, 0x80, 0x80, 0x80, 0x80, 0x10), 0x1a]);
reject("offset truncated", [...i, ...simd(0x00, 0, 0x80)]);
reject("no memory store", [...i, ...v, ...simd(0x0b, 0, 0)], { nomemory: true });
reject("no memory unreachable", [0x00, ...simd(0x00, 0, 0)], { nomemory: true });
reject("unreachable is accepted", [0x00, ...simd(0x00, 0, 0), ...simd(0x0b, 0, 0), ...simd(0x6e), ...simd(0x0d, ...range(0, 15)), ...simd(0x54, 0, 0, 0), 0x1a]);
reject("unreachable typed", [0x00, ...i, ...i, ...simd(0x6e), 0x1a]);
reject("load pointer", [...l, ...simd(0x00, 0, 0), 0x1a]);
reject("load empty", [...simd(0x00, 0, 0), 0x1a]);
reject("store value", [...i, ...i, ...simd(0x0b, 0, 0)]);
reject("store pointer", [...l, ...v, ...simd(0x0b, 0, 0)]);
reject("store empty", [...simd(0x0b, 0, 0)]);
reject("load lane value", [...i, ...i, ...simd(0x54, 0, 0, 0), 0x1a]);
reject("store lane value", [...i, ...i, ...simd(0x58, 0, 0, 0)]);
reject("splat i32", [...l, ...simd(0x0f), 0x1a]);
reject("splat i64", [...i, ...simd(0x12), 0x1a]);
reject("splat f32", [...d, ...simd(0x13), 0x1a]);
reject("splat f64", [...f, ...simd(0x14), 0x1a]);
reject("splat empty", [...simd(0x0f), 0x1a]);
reject("shift vector", [...i, ...i, ...simd(0x6b), 0x1a]);
reject("shift count", [...v, ...l, ...simd(0x6b), 0x1a]);
reject("shift empty", [...v, ...simd(0x6b), 0x1a]);
reject("unary", [...i, ...simd(0x4d), 0x1a]);
reject("unary empty", [...simd(0x4d), 0x1a]);
reject("test", [...i, ...simd(0x53), 0x1a]);
reject("binary left", [...i, ...v, ...simd(0x6e), 0x1a]);
reject("binary right", [...v, ...i, ...simd(0x6e), 0x1a]);
reject("binary empty", [...v, ...simd(0x6e), 0x1a]);
reject("extmul left", [...i, ...v, ...simd(0x9c), 0x1a]);
reject("extmul right", [...v, ...i, ...simd(0xdf), 0x1a]);
for (const op of [0x52, 0x105, 0x109, 0x113]) {
    reject("ternary 0 " + hexOp(op), [...i, ...v, ...v, ...simd(op), 0x1a]);
    reject("ternary 1 " + hexOp(op), [...v, ...i, ...v, ...simd(op), 0x1a]);
    reject("ternary 2 " + hexOp(op), [...v, ...v, ...i, ...simd(op), 0x1a]);
}
reject("shuffle operand", [...v, ...i, ...simd(0x0d, ...range(0, 15)), 0x1a]);
reject("extract operand", [...i, ...simd(0x1b, 0), 0x1a]);
reject("replace vector", [...i, ...i, ...simd(0x1c, 0), 0x1a]);
reject("replace scalar", [...v, ...l, ...simd(0x1c, 0), 0x1a]);
reject("extract result", [...v, ...simd(0x1d, 0), 0x41, 0, 0x6a, 0x1a]);
reject("vector left on the stack", [...v]);
