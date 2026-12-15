// One `// ----` chunk per opcode family, run with the text above the first
// marker in a shell of its own, under the default limits. One block per family. Each prints an accepted module, the error of a
// rejected one, the error of a trapping call and values round-tripped through
// the boundary. The golden output is the pinned native shell's.

function u(n) {
    n = BigInt(n);
    const out = [];
    do {
        let byte = Number(n & 127n);
        n >>= 7n;
        out.push(n ? byte | 128 : byte);
    } while (n);
    return out;
}
function s(n) {
    n = BigInt(n);
    const out = [];
    for (;;) {
        const byte = Number(n & 127n);
        n >>= 7n;
        if ((n === 0n && !(byte & 64)) || (n === -1n && byte & 64)) {
            out.push(byte);
            return out;
        }
        out.push(byte | 128);
    }
}
const vec = items => [...u(items.length), ...items.flat()];
const name = text => vec([...text].map(c => c.charCodeAt(0)));
const section = (id, body) => (body ? [id, ...u(body.length), ...body] : []);

const I32 = 0x7f, I64 = 0x7e, F32 = 0x7d, F64 = 0x7c, V128 = 0x7b;
const FUNCREF = 0x70, EXTERNREF = 0x6f, EXNREF = 0x69, I31REF = 0x6c, ANYREF = 0x6e;
const ref = index => [0x64, ...s(index)];
const refNull = index => [0x63, ...s(index)];
const fn = (params, results) => [0x60, ...vec(params), ...vec(results)];
const i32 = n => [0x41, ...s(n)];
const i64 = n => [0x42, ...s(n)];
const f32 = x => [0x43, ...new Uint8Array(new Float32Array([x]).buffer)];
const f64 = x => [0x44, ...new Uint8Array(new Float64Array([x]).buffer)];
const get = i => [0x20, ...u(i)];
const set = i => [0x21, ...u(i)];
const tee = i => [0x22, ...u(i)];
const END = 0x0b;

// `funcs` are [type index, body, locals]; every one is exported as f0, f1, ...
function bytes(m) {
    const funcs = m.funcs || [];
    const imports = m.imports || [];
    const imported = imports.filter(i => i[2][0] === 0).length;
    const exports = funcs.map((_, i) => [name("f" + i), 0, u(imported + i)].flat());
    for (const [n, kind, index] of m.exports || [])
        exports.push([name(n), kind, u(index)].flat());
    const code = funcs.map(([, body, locals]) => {
        const all = [...vec((locals || []).map(t => [1, ...[t].flat()])), ...body, END];
        return [...u(all.length), ...all];
    });
    return new Uint8Array([
        0, 97, 115, 109, 1, 0, 0, 0,
        ...section(1, vec(m.types)),
        ...section(2, imports.length ? vec(imports.map(([a, b, d]) => [...name(a), ...name(b), ...d])) : null),
        ...section(3, funcs.length ? vec(funcs.map(f => u(f[0]))) : null),
        ...section(4, m.tables ? vec(m.tables) : null),
        ...section(5, m.memories ? vec(m.memories) : null),
        ...section(13, m.tags ? vec(m.tags.map(t => [0, ...u(t)])) : null),
        ...section(6, m.globals ? vec(m.globals) : null),
        ...section(7, exports.length ? vec(exports) : null),
        ...section(9, m.elements ? vec(m.elements) : null),
        ...section(12, m.datacount !== undefined ? u(m.datacount) : null),
        ...section(10, code.length ? vec(code) : null),
        ...section(11, m.datas ? vec(m.datas) : null),
    ]);
}

function show(value) {
    if (typeof value === "bigint") return value + "n";
    if (Object.is(value, -0)) return "-0";
    if (Array.isArray(value)) return "[" + value.map(show).join(" ") + "]";
    if (value === null || value === undefined) return String(value);
    if (typeof value === "function") return "function " + value.name;
    if (typeof value === "string") return JSON.stringify(value);
    return String(value);
}
// An error without the source text the shell appends to it.
const clean = e =>
    e instanceof Error
        ? e.constructor.name + ": " + e.message.replace(/ \(evaluating [^]*$/, "")
        : "threw " + Object.prototype.toString.call(e);
// Past the threshold at which a function is compiled, so that the later runs
// are of compiled code. The last run is the one printed.
const REPEAT = 12;
function attempt(label, run, times) {
    let out;
    for (let i = 0; i < (times || REPEAT); i++) {
        try {
            out = show(run());
        } catch (e) {
            out = clean(e);
        }
    }
    print(label + " " + out);
}
const instantiate = (m, imports, options) =>
    new WebAssembly.Instance(new WebAssembly.Module(bytes(m), options), imports).exports;

// `rejected` differs from the accepted module only in what it names.
function family(title, accepted, o) {
    print("== " + title);
    let x;
    attempt("accepted", () => {
        const valid = WebAssembly.validate(bytes(accepted), o.options);
        x = instantiate(accepted, o.imports && o.imports(), o.options);
        return valid;
    }, 1);
    for (const rejected of o.rejected)
        attempt("rejected", () => {
            const valid = WebAssembly.validate(bytes(rejected), o.options);
            instantiate(rejected, o.imports && o.imports(), o.options);
            return valid;
        }, 1);
    for (const [label, run] of o.trapping)
        attempt("trapping " + label, () => run(x));
    for (const [label, run] of o.roundtrip)
        attempt("roundtrip " + label, () => run(x));
}
// The same module with one function's body replaced.
const withBody = (m, index, body, locals) => ({
    ...m,
    funcs: m.funcs.map((f, i) => (i === index ? [f[0], body, locals || f[2]] : f)),
});
const each = (values, f) => values.map(v => f(v));

var thing2 = {};
function numeric(title, T, binary, unary, comparisons, inputs, o) {
    const types = [fn([T, T], [T]), fn([T], [T]), fn([T, T], [I32])];
    const funcs = [
        ...binary.map(op => [0, [...get(0), ...get(1), op]]),
        ...unary.map(op => [1, [...get(0), op]]),
        ...comparisons.map(op => [2, [...get(0), ...get(1), op]]),
        // A result converted by a trapping instruction.
        ...(o.converted ? [[2, [...get(0), ...get(1), ...o.converted]]] : []),
    ];
    const m = { types, funcs };
    const B = binary.length, U = unary.length;
    const run = (x, i, ...args) => {
        try {
            return x["f" + i](...args);
        } catch (e) {
            return "trap";
        }
    };
    const pairs = [];
    for (const a of inputs)
        for (const b of inputs) pairs.push([a, b]);
    family(title, m, {
        rejected: [withBody(m, 0, [...get(0), ...(T === I32 ? i64(0) : i32(0)), binary[0]])],
        trapping: o.converted
            ? [["converted nan", x => x["f" + (B + U + comparisons.length)](0, 0)]]
            : o.trapping,
        roundtrip: [
            ...binary.map((op, i) => ["binary " + op, x => pairs.map(([a, b]) => run(x, i, a, b))]),
            ...unary.map((op, i) => ["unary " + op, x => inputs.map(a => run(x, B + i, a))]),
            ["comparisons", x => comparisons.map((_, i) => pairs.map(([a, b]) => run(x, B + U + i, a, b)).join(""))],
            ...o.roundtrip,
        ],
    });
}
const range = (a, b) => Array.from({ length: b - a + 1 }, (_, i) => a + i);

// ---- control ----
{
    const types = [fn([I32], [I32]), fn([], [])];
    const m = {
        types,
        funcs: [
            // br_table
            [0, [0x02, 0x40, 0x02, 0x40, 0x02, 0x40, ...get(0), 0x0e, 2, 0, 1, 2, END,
                ...i32(10), 0x0f, END, ...i32(20), 0x0f, END, ...i32(30)]],
            // loop, br_if, br
            [0, [0x02, 0x40, 0x03, 0x40, ...get(0), 0x45, 0x0d, 1, ...get(1), ...get(0), 0x6a, ...set(1),
                ...get(0), ...i32(1), 0x6b, ...set(0), 0x0c, 0, END, END, ...get(1)], [I32]],
            // if/else with a result
            [0, [...get(0), 0x04, I32, ...i32(1), 0x05, ...i32(2), END]],
            // nop, unreachable
            [0, [0x01, ...get(0), 0x04, 0x40, 0x00, END, ...i32(5)]],
        ],
    };
    family("control", m, {
        rejected: [withBody(m, 0, [0x0c, 9]), withBody(m, 2, [...get(0), 0x04, I32, ...i32(1), END])],
        trapping: [["unreachable", x => x.f3(1)]],
        roundtrip: [
            ["br_table", x => each([0, 1, 2, -1], x.f0)],
            ["loop", x => each([0, 1, 100], x.f1)],
            ["if", x => each([0, 1], x.f2)],
            ["nop", x => x.f3(0)],
        ],
    });
}
// ---- calls ----
{
    const m = {
        types: [fn([I32], [I32]), fn([], [I32])],
        tables: [[FUNCREF, 0, 3]],
        elements: [[0, ...i32(0), END, ...vec([0, 1])]],
        funcs: [
            [0, [...get(0), ...i32(1), 0x6a]],
            [1, [...i32(7)]],
            [0, [...i32(5), ...get(0), 0x11, 0, 0]],
            [0, [...get(0), 0x10, 0, 0x10, 0]],
        ],
    };
    family("call", m, {
        rejected: [withBody(m, 3, [0x10, 99]), withBody(m, 2, [...get(0), 0x11, 5, 0])],
        trapping: [
            ["signature", x => x.f2(1)],
            ["null", x => x.f2(2)],
            ["bounds", x => x.f2(9)],
        ],
        roundtrip: [["indirect", x => x.f2(0)], ["direct", x => x.f3(40)]],
    });
}
// ---- parametric ----
{
    const m = {
        types: [fn([I32, I32, I32], [I32]), fn([I64, I64, I32], [I64]), fn([I32], [I32])],
        funcs: [
            [0, [...get(0), ...get(1), ...get(2), 0x1b]],
            [1, [...get(0), ...get(1), ...get(2), 0x1c, 1, I64]],
            [2, [...i32(9), 0x1a, ...i32(1), ...get(0), 0x6d]],
        ],
    };
    family("parametric", m, {
        rejected: [withBody(m, 0, [...get(0), ...i64(1), ...get(2), 0x1b]), withBody(m, 2, [0x1a, ...i32(0)])],
        trapping: [["after drop", x => x.f2(0)]],
        roundtrip: [
            ["select", x => [x.f0(1, 2, 1), x.f0(1, 2, 0)]],
            ["select t", x => [x.f1(-1n, 1n << 62n, 1), x.f1(-1n, 1n << 62n, 0)]],
        ],
    });
}
// ---- variables ----
{
    const m = {
        types: [fn([I32], [I32]), fn([], [I32]), fn([], [I64]), fn([I32], [])],
        globals: [[I32, 1, ...i32(0), END], [I64, 0, ...i64(5), END]],
        funcs: [
            [0, [...get(0), 0x24, 0, 0x23, 0]],
            [0, [...get(0), ...tee(1), ...get(1), 0x6a], [I32]],
            [3, [...get(0), 0x24, 0, ...get(0), 0x45, 0x04, 0x40, 0x00, END]],
            [1, [0x23, 0]],
            [2, [0x23, 1]],
        ],
    };
    family("variable", m, {
        rejected: [withBody(m, 0, [...i64(0), 0x24, 1, ...i32(0)]), withBody(m, 1, [...get(9)])],
        trapping: [["after set", x => x.f2(0)]],
        roundtrip: [
            ["global", x => x.f0(-5)],
            ["tee", x => x.f1(21)],
            ["effect before trap", x => x.f3()],
            ["const", x => x.f4()],
        ],
    });
}
// ---- tables ----
{
    const m = {
        types: [
            fn([I32], [EXTERNREF]), fn([I32, EXTERNREF], []), fn([], [I32]),
            fn([I32], [I32]), fn([I32, EXTERNREF, I32], []), fn([I32, I32, I32], []), fn([], []),
        ],
        tables: [[EXTERNREF, 1, 2, 30], [FUNCREF, 0, 4]],
        elements: [[1, 0, ...vec([0, 1])]],
        funcs: [
            [0, [...get(0), 0x25, 0]],
            [1, [...get(0), ...get(1), 0x26, 0]],
            [2, [0xfc, 16, 0]],
            [3, [0xd0, EXTERNREF, ...get(0), 0xfc, 15, 0]],
            [4, [...get(0), ...get(1), ...get(2), 0xfc, 17, 0]],
            [5, [...get(0), ...get(1), ...get(2), 0xfc, 14, 0, 0]],
            [5, [...get(0), ...get(1), ...get(2), 0xfc, 12, 0, 1]],
            [6, [0xfc, 13, 0]],
            [3, [...get(0), 0x25, 1, 0xd1]],
        ],
    };
    const thing = { toString: () => "thing" };
    family("table", m, {
        rejected: [withBody(m, 1, [...i32(0), ...i32(1), 0x26, 0]), withBody(m, 2, [0xfc, 16, 7])],
        trapping: [
            ["get", x => x.f0(99)],
            ["set", x => x.f1(99, thing)],
            ["fill", x => x.f4(1, thing, 99)],
            ["copy", x => x.f5(0, 0, 99)],
            ["init", x => x.f6(3, 0, 2)],
        ],
        roundtrip: [
            ["identity", x => (x.f1(0, thing), x.f0(0) === thing)],
            ["size", x => x.f2()],
            ["grow", x => [x.f3(1), x.f2()]],
            ["fill and copy", x => (x.f4(0, thing, 2), x.f5(1, 0, 1), x.f0(1) === thing)],
            ["init", x => (x.f6(0, 0, 2), [x.f8(0), x.f8(1), x.f8(2)])],
            ["drop", x => (x.f7(), x.f6(0, 0, 0), "dropped")],
            ["init after drop", x => x.f6(0, 0, 1)],
        ],
    });
}
// ---- memory loads and stores ----
{
    const loads = [[0x28, I32], [0x29, I64], [0x2a, F32], [0x2b, F64], [0x2c, I32], [0x2d, I32],
        [0x2e, I32], [0x2f, I32], [0x30, I64], [0x31, I64], [0x32, I64], [0x33, I64], [0x34, I64], [0x35, I64]];
    const stores = [[0x36, I32], [0x37, I64], [0x38, F32], [0x39, F64], [0x3a, I32], [0x3b, I32],
        [0x3c, I64], [0x3d, I64], [0x3e, I64]];
    const types = [];
    const type = (p, r) => types.push(fn(p, r)) - 1;
    const funcs = [
        ...loads.map(([op, t]) => [type([I32], [t]), [...get(0), op, 0, 0]]),
        ...stores.map(([op, t]) => [type([I32, t], []), [...get(0), ...get(1), op, 0, 0]]),
    ];
    const m = {
        types,
        funcs,
        memories: [[1, 1, 2]],
        datas: [[0, ...i32(8), END, ...vec([0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87])]],
    };
    const S = loads.length;
    family("memory load and store", m, {
        rejected: [withBody(m, 0, [...get(0), 0x28, 3, 0]), withBody(m, 0, [...i64(0), 0x28, 0, 0])],
        trapping: [
            ["load", x => x.f0(65533)],
            ["load high", x => x.f1(-1)],
            ["store", x => x["f" + (S + 1)](65532, -1n)],
            ["nothing written", x => x.f0(65532)],
        ],
        roundtrip: [
            ["loads", x => loads.map((_, i) => x["f" + i](8))],
            ["stores", x => stores.map(([, t], i) => {
                const at = 64 + 8 * i;
                const value = t === I64 ? -81985529216486895n : t === I32 ? -19088744 : -1.5;
                x["f" + (S + i)](at, value);
                return x.f1(at);
            })],
            ["nan bits", x => (x["f" + (S + 2)](200, NaN), x.f0(200) >>> 0)],
        ],
    });
}
// ---- bulk memory ----
{
    const m = {
        types: [fn([], [I32]), fn([I32], [I32]), fn([I32, I32, I32], []), fn([], []), fn([I32], [I32])],
        memories: [[1, 1, 2]],
        datacount: 1,
        datas: [[1, ...vec([1, 2, 3, 4])]],
        funcs: [
            [0, [0x3f, 0]],
            [1, [...get(0), 0x40, 0]],
            [2, [...get(0), ...get(1), ...get(2), 0xfc, 11, 0]],
            [2, [...get(0), ...get(1), ...get(2), 0xfc, 10, 0, 0]],
            [2, [...get(0), ...get(1), ...get(2), 0xfc, 8, 0, 0]],
            [3, [0xfc, 9, 0]],
            [4, [...get(0), 0x28, 0, 0]],
        ],
    };
    family("bulk memory", m, {
        rejected: [{ ...m, datacount: undefined }, withBody(m, 5, [0xfc, 9, 5])],
        trapping: [
            ["fill", x => x.f2(65535, 1, 2)],
            ["copy", x => x.f3(0, 65535, 2)],
            ["init", x => x.f4(0, 3, 2)],
        ],
        roundtrip: [
            ["size", x => x.f0()],
            ["init", x => (x.f4(0, 0, 4), x.f6(0))],
            ["fill", x => (x.f2(4, 0xab, 4), x.f6(4) >>> 0)],
            ["copy", x => (x.f3(1, 0, 4), x.f6(1))],
            ["grow", x => [x.f1(1), x.f0(), x.f1(1)]],
            ["drop", x => (x.f5(), x.f4(0, 0, 0), "dropped")],
            ["init after drop", x => x.f4(0, 0, 1)],
        ],
    });
}
// ---- numeric operators ----
numeric("i32", I32, range(0x6a, 0x78), [0x67, 0x68, 0x69], range(0x46, 0x4f),
    [0, -1, 7, -2147483648], {
        trapping: [
            ["div zero", x => x.f3(1, 0)],
            ["div overflow", x => x.f3(-2147483648, -1)],
            ["rem zero", x => x.f6(1, 0)],
        ],
        roundtrip: [],
    });
numeric("i64", I64, range(0x7c, 0x8a), [0x79, 0x7a, 0x7b], range(0x51, 0x5a),
    [0n, -1n, 7n, -9223372036854775808n], {
        trapping: [
            ["div zero", x => x.f3(1n, 0n)],
            ["div overflow", x => x.f3(-9223372036854775808n, -1n)],
            ["rem zero", x => x.f6(1n, 0n)],
        ],
        roundtrip: [],
    });
for (const [title, T, binary, unary, comparisons] of [
    ["f32", F32, range(0x92, 0x98), range(0x8b, 0x91), range(0x5b, 0x60)],
    ["f64", F64, range(0xa0, 0xa6), range(0x99, 0x9f), range(0x61, 0x66)],
])
    numeric(title, T, binary, unary, comparisons, [-0, 1.5, -2.5, Infinity, NaN], {
        // Float operators do not trap: the trap is of a conversion of a result,
        // here of 0 / 0.
        converted: T === F32 ? [0x95, 0xa8] : [0xa3, 0xaa],
        roundtrip: [],
    });
// ---- conversions ----
{
    const cases = [
        [0xa7, I64, I32], [0xa8, F32, I32], [0xa9, F32, I32], [0xaa, F64, I32], [0xab, F64, I32],
        [0xac, I32, I64], [0xad, I32, I64], [0xae, F32, I64], [0xaf, F32, I64], [0xb0, F64, I64],
        [0xb1, F64, I64], [0xb2, I32, F32], [0xb3, I32, F32], [0xb4, I64, F32], [0xb5, I64, F32],
        [0xb6, F64, F32], [0xb7, I32, F64], [0xb8, I32, F64], [0xb9, I64, F64], [0xba, I64, F64],
        [0xbb, F32, F64], [0xbc, F32, I32], [0xbd, F64, I64], [0xbe, I32, F32], [0xbf, I64, F64],
    ];
    const saturating = [
        [0, F32, I32], [1, F32, I32], [2, F64, I32], [3, F64, I32],
        [4, F32, I64], [5, F32, I64], [6, F64, I64], [7, F64, I64],
    ];
    const types = [];
    const type = (p, r) => types.push(fn([p], [r])) - 1;
    const m = {
        types,
        funcs: [
            ...cases.map(([op, p, r]) => [type(p, r), [...get(0), op]]),
            ...saturating.map(([op, p, r]) => [type(p, r), [...get(0), 0xfc, op]]),
        ],
    };
    const inputs = { [I32]: [0, -1, 2147483647], [I64]: [0n, -1n, 1n << 40n], [F32]: [0, -1.5, 3e9, NaN], [F64]: [0, -1.5, 3e19, NaN] };
    const all = (x, list, base) => list.map(([, p], i) => inputs[p].map(v => {
        try {
            return show(x["f" + (base + i)](v));
        } catch (e) {
            return "trap";
        }
    }).join(" ")).join("|");
    family("conversion", m, {
        rejected: [withBody(m, 0, [...i32(0), 0xa7])],
        trapping: [["nan", x => x.f1(NaN)], ["overflow", x => x.f3(3e19)], ["negative unsigned", x => x.f4(-1)]],
        roundtrip: [["trapping set", x => all(x, cases, 0)], ["saturating set", x => all(x, saturating, cases.length)]],
    });
}
// ---- sign extension ----
{
    const m = {
        types: [fn([I32], [I32]), fn([I64], [I64])],
        funcs: [
            [0, [...get(0), 0xc0]], [0, [...get(0), 0xc1]], [1, [...get(0), 0xc2]],
            [1, [...get(0), 0xc3]], [1, [...get(0), 0xc4]],
            // Divides by the extended value.
            [0, [...i32(1), ...get(0), 0xc0, 0x6d]],
        ],
    };
    family("sign extension", m, {
        rejected: [withBody(m, 2, [...i32(0), 0xc2])],
        trapping: [["low byte zero", x => x.f5(256)]],
        roundtrip: [
            ["i32", x => each([0x7f, 0x80, 0xffff, 0x8000], v => [x.f0(v), x.f1(v)])],
            ["i64", x => each([0x80n, 0x8000n, 0x80000000n], v => [x.f2(v), x.f3(v), x.f4(v)])],
        ],
    });
}
// ---- references ----
{
    const EQREF = 0x6d;
    const m = {
        types: [fn([], [FUNCREF]), fn([EXTERNREF], [I32]), fn([EXTERNREF], [EXTERNREF]), fn([I32, I32], [I32])],
        funcs: [
            [0, [0xd0, FUNCREF]],
            [0, [0xd2, 0]],
            [1, [...get(0), 0xd1]],
            [2, [...get(0), 0xd4]],
            [1, [0x02, 0x40, ...get(0), 0xd5, 0, 0x1a, ...i32(0), 0x0f, END, ...i32(1)]],
            [1, [0x02, 0x64, EXTERNREF, ...get(0), 0xd6, 0, ...i32(1), 0x0f, END, 0x1a, ...i32(0)]],
            [3, [...get(0), 0xfb, 28, ...get(1), 0xfb, 28, 0xd3]],
        ],
    };
    family("reference", m, {
        rejected: [withBody(m, 2, [...i32(0), 0xd1]), withBody(m, 3, [...i32(0), 0xd4])],
        trapping: [["as_non_null", x => x.f3(null)]],
        roundtrip: [
            ["null", x => [x.f0(), x.f1() === x.f1, x.f2(null), x.f2(undefined)]],
            ["identity", x => each([thing2, "s", 1.5, undefined], v => x.f3(v) === v)],
            ["br_on_null", x => [x.f4(null), x.f4(1)]],
            ["br_on_non_null", x => [x.f5(null), x.f5(1)]],
            ["eq", x => [x.f6(5, 5), x.f6(5, 6)]],
        ],
    });
}
// ---- typed function references ----
{
    const m = {
        types: [fn([I32], [I32]), fn([I32, I32], [I32])],
        funcs: [
            [0, [...get(0), ...i32(2), 0x6c]],
            [1, [0x02, 0x63, 0, 0xd0, 0, ...get(0), 0x45, 0x0d, 0, 0x1a, 0xd2, 0, END, ...set(2), ...get(1), ...get(2), 0x14, 0], [[0x63, 0]]],
            [1, [0x02, 0x63, 0, 0xd0, 0, ...get(0), 0x45, 0x0d, 0, 0x1a, 0xd2, 0, END, ...set(2), ...get(1), ...get(2), 0x15, 0], [[0x63, 0]]],
        ],
    };
    family("typed function reference", m, {
        rejected: [
            withBody(m, 1, [...get(1), 0xd0, 0, 0x14, 1]),
            withBody(m, 1, [...get(1), ...get(0), 0x14, 0]),
        ],
        trapping: [["null call_ref", x => x.f1(0, 3)], ["null return_call_ref", x => x.f2(0, 3)]],
        roundtrip: [
            ["call_ref", x => x.f1(1, 21)],
            ["return_call_ref", x => x.f2(1, 50)],
            // An immutable global is imported by subtyping: a nullable one is no `(ref func)`.
            ...[
                ["funcref global", [0x70, 0, 0xd0, 0x70, END]],
                ["(ref func) global", [0x64, 0x70, 0, 0xd2, 0, END]],
            ].flatMap(([from, global]) =>
                [
                    ["(ref func)", [0x64, 0x70]],
                    ["(ref null func)", [0x63, 0x70]],
                    ["funcref", [0x70]],
                ].map(([into, type]) => [
                    "import of a " + from + " as " + into,
                    () => {
                        const g = instantiate({ types: [fn([], [])], funcs: [[0, []]], globals: [global], exports: [["g", 3, 0]] }).g;
                        instantiate({ types: [], imports: [["m", "g", [3, ...type, 0]]] }, { m: { g } });
                        return "linked";
                    },
                ])
            ),
        ],
    });
}
// ---- tail calls ----
{
    const m = {
        types: [fn([I32, I32], [I32]), fn([I32], [I64])],
        tables: [[FUNCREF, 0, 1]],
        elements: [[0, ...i32(0), END, ...vec([0])]],
        funcs: [
            [0, [...get(0), 0x45, 0x04, 0x40, ...get(1), 0x0f, END, ...get(0), ...i32(1), 0x6b, ...get(1), ...i32(1), 0x6a, 0x12, 0]],
            [0, [...get(0), ...i32(0), ...get(1), 0x13, 0, 0]],
        ],
    };
    family("tail call", m, {
        rejected: [withBody(m, 0, [0x12, 2]), withBody(m, 0, [...get(0), 0x12, 9])],
        trapping: [["return_call_indirect bounds", x => x.f1(1, 5)]],
        roundtrip: [["deep", x => x.f0(100000, 0)], ["indirect", x => x.f1(10, 0)]],
    });
}
// ---- multiple values ----
{
    const m = {
        types: [fn([I32, I32], [I32, I32]), fn([I32, I32], [I32]), fn([I32], [I32])],
        funcs: [
            [0, [...get(1), ...get(0)]],
            [1, [...get(0), ...get(1), 0x02, 1, 0x6b, END]],
            [0, [...get(0), ...get(1), 0x10, 0, 0x10, 0]],
            // A loop with parameters.
            [2, [...i32(0), ...get(0), 0x03, 0, ...set(0), ...get(0), 0x6a, ...get(0), ...i32(1), 0x6b, ...tee(0), ...get(0), 0x0d, 0, END, 0x1a]],
            [1, [...get(0), ...get(1), 0x10, 0, 0x6e]],
        ],
    };
    family("multi-value", m, {
        rejected: [withBody(m, 0, [...get(1)]), withBody(m, 1, [...get(0), 0x02, 1, 0x6b, END])],
        trapping: [["after swap", x => x.f4(0, 3)]],
        roundtrip: [["swap", x => x.f0(1, 2)], ["block", x => x.f1(10, 3)], ["twice", x => x.f2(1, 2)], ["loop", x => x.f3(5)]],
    });
}
// ---- GC structs ----
{
    const fields = vec([[I32, 1], [I64, 0], [0x78, 1], [0x77, 1]]);
    const m = {
    };
    m.types = [
        [0x5f, ...fields],
        [0x60, 4, I32, I64, I32, I32, 1, ...refNull(0)],
        [0x60, 1, ...refNull(0), 1, I32],
        [0x60, 1, ...refNull(0), 1, I64],
        [0x60, 2, ...refNull(0), I32, 0],
        [0x60, 0, 1, ...refNull(0)],
    ];
    m.funcs = [
        [1, [...get(0), ...get(1), ...get(2), ...get(3), 0xfb, 0, 0]],
        [2, [...get(0), 0xfb, 2, 0, 0]],
        [3, [...get(0), 0xfb, 2, 0, 1]],
        [2, [...get(0), 0xfb, 3, 0, 2]],
        [2, [...get(0), 0xfb, 4, 0, 2]],
        [2, [...get(0), 0xfb, 3, 0, 3]],
        [4, [...get(0), ...get(1), 0xfb, 5, 0, 0]],
        [5, [0xfb, 1, 0]],
    ];
    const made = x => x.f0(-7, 1n << 50n, 200, 40000);
    family("GC struct", m, {
        rejected: [
            withBody(m, 2, [...get(0), ...i64(1), 0xfb, 5, 0, 1, ...i64(0)]),
            withBody(m, 1, [...get(0), 0xfb, 2, 0, 9]),
            withBody(m, 3, [...get(0), 0xfb, 2, 0, 2]),
        ],
        trapping: [["get null", x => x.f1(null)], ["set null", x => x.f6(null, 1)]],
        roundtrip: [
            ["fields", x => { const r = made(x); return [x.f1(r), x.f2(r), x.f3(r), x.f4(r), x.f5(r)]; }],
            ["set", x => { const r = made(x); x.f6(r, 99); return x.f1(r); }],
            ["default", x => { const r = x.f7(); return [x.f1(r), x.f2(r)]; }],
        ],
    });
}
// ---- GC arrays ----
{
    const A = refNull(0), F = refNull(1);
    const m = {
        types: [
            [0x5e, 0x78, 1],
            [0x5e, FUNCREF, 1],
            [0x60, 2, I32, I32, 1, ...A],
            [0x60, 2, ...A, I32, 1, I32],
            [0x60, 3, ...A, I32, I32, 0],
            [0x60, 1, ...A, 1, I32],
            [0x60, 4, ...A, I32, I32, I32, 0],
            [0x60, 5, ...A, I32, ...A, I32, I32, 0],
            [0x60, 2, I32, I32, 1, ...F],
            [0x60, 2, ...F, I32, 1, I32],
            [0x60, 4, ...F, I32, I32, I32, 0],
        ],
        datacount: 1,
        datas: [[1, ...vec([10, 20, 30, 40, 250])]],
        elements: [[1, 0, ...vec([0, 1])]],
        funcs: [
            [2, [...get(0), ...get(1), 0xfb, 6, 0]],
            [3, [...get(0), ...get(1), 0xfb, 13, 0]],
            [4, [...get(0), ...get(1), ...get(2), 0xfb, 14, 0]],
            [5, [...get(0), 0xfb, 15]],
            [6, [...get(0), ...get(1), ...get(2), ...get(3), 0xfb, 16, 0]],
            [7, [...get(0), ...get(1), ...get(2), ...get(3), ...get(4), 0xfb, 17, 0, 0]],
            [2, [...get(0), ...get(1), 0xfb, 9, 0, 0]],
            [6, [...get(0), ...get(1), ...get(2), ...get(3), 0xfb, 18, 0, 0]],
            [2, [...get(0), 0xfb, 7, 0]],
            [2, [...get(0), ...get(1), 0xfb, 8, 0, 2]],
            [3, [...get(0), ...get(1), 0xfb, 12, 0]],
            [8, [...get(0), ...get(1), 0xfb, 10, 1, 0]],
            [9, [...get(0), ...get(1), 0xfb, 11, 1, 0xd1]],
            [10, [...get(0), ...get(1), ...get(2), ...get(3), 0xfb, 19, 1, 0]],
        ],
    };
    const items = (x, a) => Array.from({ length: x.f3(a) }, (_, i) => x.f1(a, i));
    family("GC array", m, {
        rejected: [
            withBody(m, 2, [...get(0), ...get(1), ...i64(0), 0xfb, 14, 0]),
            withBody(m, 1, [...get(0), ...get(1), 0xfb, 11, 0]),
            withBody(m, 6, [...get(0), ...get(1), 0xfb, 9, 0, 3]),
        ],
        trapping: [
            ["get bounds", x => x.f1(x.f0(1, 2), 2)],
            ["get null", x => x.f1(null, 0)],
            ["set bounds", x => x.f2(x.f0(1, 2), -1, 0)],
            ["fill", x => x.f4(x.f0(1, 2), 1, 0, 2)],
            ["copy", x => x.f5(x.f0(1, 2), 0, x.f0(1, 2), 1, 2)],
            ["new_data", x => x.f6(3, 3)],
            ["init_data", x => x.f7(x.f0(1, 2), 0, 0, 3)],
            ["new_elem", x => x.f11(1, 2)],
            ["init_elem", x => x.f13(x.f11(0, 2), 1, 0, 2)],
        ],
        roundtrip: [
            ["new", x => items(x, x.f0(0x1ff, 3))],
            ["default", x => items(x, x.f8(2, 0))],
            ["fixed", x => items(x, x.f9(5, 6))],
            ["signed", x => [x.f1(x.f0(250, 1), 0), x.f10(x.f0(250, 1), 0)]],
            ["set and fill", x => { const a = x.f0(0, 4); x.f2(a, 1, 9); x.f4(a, 2, 7, 2); return items(x, a); }],
            ["copy", x => { const a = x.f6(0, 4); x.f5(a, 1, a, 0, 3); return items(x, a); }],
            ["data", x => { const a = x.f0(0, 4); x.f7(a, 1, 2, 3); return items(x, a); }],
            ["elem", x => { const a = x.f11(0, 2); return [x.f12(a, 0), x.f12(a, 1)]; }],
        ],
    });
}
// ---- casts and i31 ----
{
    const I31HEAP = 0x6c, STRUCTHEAP = 0x6b;
    const m = {
        types: [
            [0x5f, 1, I32, 0],
            [0x60, 1, I32, 1, I32],
            [0x60, 1, EXTERNREF, 1, I32],
            [0x60, 1, EXTERNREF, 1, EXTERNREF],
            [0x60, 0, 1, EXTERNREF],
        ],
        funcs: [
            [1, [...get(0), 0xfb, 28, 0xfb, 29]],
            [1, [...get(0), 0xfb, 28, 0xfb, 30]],
            [2, [...get(0), 0xfb, 26, 0xfb, 20, I31HEAP]],
            [2, [...get(0), 0xfb, 26, 0xfb, 21, STRUCTHEAP]],
            [2, [...get(0), 0xfb, 26, 0xfb, 22, I31HEAP, 0xfb, 29]],
            [3, [...get(0), 0xfb, 26, 0xfb, 27]],
            // br_on_cast anyref to i31ref
            [2, [0x02, 0x64, I31HEAP, ...get(0), 0xfb, 26, 0xfb, 24, 1, 0, ANYREF, I31HEAP, 0x1a, ...i32(-1), 0x0f, END, 0xfb, 29]],
            [2, [0x02, ANYREF, ...get(0), 0xfb, 26, 0xfb, 25, 1, 0, ANYREF, I31HEAP, 0xfb, 29, 0x0f, END, 0x1a, ...i32(-2)]],
            [4, [...i32(3), 0xfb, 0, 0, 0xfb, 27]],
            [2, [...get(0), 0xfb, 26, 0xfb, 23, 0, 0xfb, 2, 0, 0]],
        ],
    };
    family("GC cast", m, {
        rejected: [
            withBody(m, 2, [...get(0), 0xfb, 20, I31HEAP]),
            withBody(m, 0, [...i64(0), 0xfb, 28, 0xfb, 29]),
        ],
        trapping: [
            ["cast string", x => x.f4("a")],
            ["cast null", x => x.f4(null)],
            ["cast struct", x => x.f9(5)],
        ],
        roundtrip: [
            ["i31", x => each([0, -1, 0x3fffffff, 0x40000000], v => [x.f0(v), x.f1(v)])],
            ["test", x => each([5, 1.5, "a", null, x.f8()], v => [x.f2(v), x.f3(v)])],
            ["cast", x => [x.f4(7), x.f9(x.f8())]],
            ["extern", x => each([thing2, 5, "a", null], v => x.f5(v) === v)],
            ["br_on_cast", x => [x.f6(9), x.f6("a"), x.f7(9), x.f7("a")]],
        ],
    });
}
// ---- legacy exceptions ----
{
    const m = {
        types: [fn([I32], []), fn([I32], [I32])],
        tags: [0],
        exports: [["tag", 4, 0]],
        funcs: [
            [1, [0x06, I32, ...get(0), 0x08, 0, 0x07, 0, END]],
            [1, [0x06, I32, 0x06, I32, ...get(0), 0x08, 0, 0x19, 0x09, 0, END, 0x07, 0, ...i32(1), 0x6a, END]],
            [1, [0x06, I32, 0x06, I32, ...get(0), 0x08, 0, 0x18, 0, 0x07, 0, ...i32(2), 0x6a, END]],
            [0, [...get(0), 0x08, 0]],
            [1, [0x06, I32, ...i32(1), ...get(0), 0x6d, 0x19, ...i32(-1), END]],
        ],
    };
    family("exception", m, {
        rejected: [withBody(m, 3, [0x09, 0]), withBody(m, 3, [0x08, 0]), withBody(m, 3, [...get(0), 0x08, 7])],
        trapping: [
            ["uncaught", x => x.f3(4)],
            ["payload", x => { try { x.f3(4); } catch (e) { return [e.is(x.tag), e.getArg(x.tag, 0)]; } }],
        ],
        roundtrip: [
            ["catch", x => x.f0(11)],
            ["rethrow", x => x.f1(20)],
            ["delegate", x => x.f2(30)],
            ["catch_all of a trap", x => x.f4(0)],
        ],
    });
}
// ---- exception references ----
{
    const m = {
        types: [fn([I32], []), fn([I32], [I32]), [0x60, 0, 2, I32, EXNREF], fn([], [])],
        tags: [0],
        funcs: [
            [1, [0x02, I32, 0x1f, 0x40, 1, 0, 0, 0, ...get(0), 0x08, 0, END, 0x00, END]],
            [1, [0x02, 2, 0x1f, 0x40, 1, 1, 0, 0, ...get(0), 0x08, 0, END, 0x00, END, 0x1a]],
            [0, [0x02, EXNREF, 0x1f, 0x40, 1, 3, 0, ...get(0), 0x08, 0, END, 0x00, END, 0x0a]],
            [3, [0xd0, EXNREF, 0x0a]],
            [1, [0x02, 0x40, 0x1f, 0x40, 1, 2, 0, ...get(0), 0x08, 0, END, 0x00, END, ...i32(12)]],
        ],
    };
    family("exception reference", m, {
        rejected: [
            withBody(m, 0, [0x02, I64, 0x1f, 0x40, 1, 0, 0, 0, END, 0x00, END, 0x1a, ...i32(0)]),
            withBody(m, 3, [...i32(0), 0x0a]),
        ],
        trapping: [["throw_ref null", x => x.f3()], ["rethrown", x => x.f2(3)]],
        roundtrip: [["catch", x => x.f0(8)], ["catch_ref", x => x.f1(9)], ["catch_all", x => x.f4(1)]],
    });
}
// ---- SIMD ----
{
    const v = op => [0xfd, ...u(op)];
    const vconst = bytes16 => [...v(12), ...bytes16];
    const A = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 128];
    const B = [255, 254, 253, 252, 251, 250, 249, 248, 0, 0, 192, 63, 0, 0, 128, 191];
    // f(0, 16) loads the operands and stores the result at 32.
    const at = address => [...i32(address), ...v(0), 4, 0];
    const store = body => [...i32(32), ...body, ...v(11), 4, 0];
    const ops = [
        ...[174, 110, 242, 14, 213, 158, 130].map(op => store([...at(0), ...at(16), ...v(op)])),
        store([...at(0), ...at(16), ...v(13), 0, 17, 2, 19, 4, 21, 6, 23, 8, 25, 10, 27, 12, 29, 14, 31]),
        store([...at(0), ...at(16), ...at(0), ...v(82)]),
        ...[227, 248].map(op => store([...at(0), ...v(op)])),
        store([...at(0), ...at(16), ...v(220)]),
        store([...i32(0), ...v(1), 3, 0]),
        store([...i32(1), ...v(9), 2, 0]),
        store([...i32(1), ...v(92), 2, 0]),
        store([...i32(3), ...at(16), ...v(84), 0, 0, 5]),
        store([...at(0), ...at(16), ...v(256)]),
    ];
    const types = [fn([], []), fn([], [I32]), fn([I32], [I32]), fn([I32], [])];
    const m = {
        types,
        memories: [[1, 1, 1]],
        datas: [[0, ...i32(0), END, ...vec([...A, ...B])]],
        funcs: [
            ...ops.map(body => [0, body]),
            [1, [...at(0), ...v(27), 3]],
            [2, [...get(0), ...v(17), ...v(27), 2]],
            [1, [...at(0), ...v(100)]],
            [1, [...at(16), ...v(83)]],
            [2, [...at(0), ...get(0), ...v(28), 1, ...v(27), 1]],
            [3, [...get(0), ...v(0), 4, 0, 0x1a]],
            [2, [...get(0), ...i32(0), 0x28, 2, 0, 0x1a, ...i32(32), 0x6a, 0x28, 2, 0]],
        ],
    };
    const n = ops.length;
    const words = x => [0, 4, 8, 12].map(i => (x["f" + (n + 6)](i) >>> 0).toString(16)).join(",");
    family("SIMD", m, {
        rejected: [
            withBody(m, n, [...at(0), ...v(27), 4]),
            withBody(m, 0, [...i32(0), ...i32(0), ...v(174), 0x1a]),
            withBody(m, n + 5, [...get(0), ...v(0), 5, 0, 0x1a]),
        ],
        trapping: [["load", x => x["f" + (n + 5)](65521)], ["load negative", x => x["f" + (n + 5)](-16)]],
        roundtrip: [
            ...ops.map((_, i) => ["op " + i, x => (x["f" + i](), words(x))]),
            ["extract", x => x["f" + n]()],
            ["splat", x => x["f" + (n + 1)](-3)],
            ["bitmask", x => x["f" + (n + 2)]()],
            ["any_true", x => x["f" + (n + 3)]()],
            ["replace", x => x["f" + (n + 4)](-77)],
        ],
    });
}
// ---- atomics ----
{
    const a = (op, align) => [0xfe, op, align, 0];
    const m = {
        types: [fn([I32], [I32]), fn([I32, I32], []), fn([I32, I32], [I32]), fn([I32, I32, I32], [I32]), fn([I32], [I64]), fn([I32, I32, I64], [I32]), fn([], [])],
        memories: [[3, 1, 1]],
        funcs: [
            [0, [...get(0), ...a(0x10, 2)]],
            [1, [...get(0), ...get(1), ...a(0x17, 2)]],
            ...[0x1e, 0x25, 0x2c, 0x33, 0x3a, 0x41].map(op => [2, [...get(0), ...get(1), ...a(op, 2)]]),
            [3, [...get(0), ...get(1), ...get(2), ...a(0x48, 2)]],
            [4, [...get(0), ...a(0x11, 3)]],
            [2, [...get(0), ...get(1), ...a(0x20, 0)]],
            [2, [...get(0), ...get(1), ...a(0x00, 2)]],
            [5, [...get(0), ...get(1), ...get(2), ...a(0x01, 2)]],
            [6, [0xfe, 3, 0]],
        ],
    };
    family("atomic", m, {
        rejected: [withBody(m, 0, [...get(0), ...a(0x10, 1)]), withBody(m, 0, [...i64(0), ...a(0x10, 2)])],
        trapping: [
            ["unaligned", x => x.f0(1)],
            ["bounds", x => x.f1(65536, 1)],
            ["unaligned rmw", x => x.f2(2, 1)],
        ],
        roundtrip: [
            ["load store", x => (x.f1(8, -2), x.f0(8))],
            ["rmw", x => (x.f1(16, 0x0f0f), [x.f2(16, 3), x.f3(16, 1), x.f4(16, 0xff), x.f5(16, 0x100), x.f6(16, 1), x.f7(16, 9), x.f0(16)])],
            ["cmpxchg", x => (x.f1(20, 5), [x.f8(20, 4, 9), x.f8(20, 5, 9), x.f0(20)])],
            ["i64", x => x.f9(8)],
            ["narrow", x => (x.f1(24, 0xff), [x.f10(24, 2), x.f0(24)])],
            ["notify and wait", x => [x.f11(28, 1), x.f12(28, 1, 0n), x.f12(28, 0, 0n)]],
            ["fence", x => x.f13()],
        ],
    });
}
// ---- multiple memories ----
{
    const arg = (align, memory, offset) => [align | 0x40, memory, offset || 0];
    const m = {
        types: [fn([I32, I32], []), fn([I32], [I32]), fn([I32, I32, I32], []), fn([], [I32])],
        memories: [[1, 1, 1], [1, 1, 2]],
        funcs: [
            [0, [...get(0), ...get(1), 0x36, ...arg(2, 1)]],
            [1, [...get(0), 0x28, ...arg(2, 1)]],
            [1, [...get(0), 0x28, 2, 0]],
            [2, [...get(0), ...get(1), ...get(2), 0xfc, 10, 0, 1]],
            [3, [0x3f, 1]],
            [1, [...get(0), 0x40, 1]],
            [2, [...get(0), ...get(1), ...get(2), 0xfc, 11, 1]],
        ],
    };
    family("multi-memory", m, {
        rejected: [withBody(m, 1, [...get(0), 0x28, ...arg(2, 2)]), withBody(m, 4, [0x3f, 2])],
        trapping: [["load", x => x.f1(65533)], ["copy", x => x.f3(0, 65535, 2)]],
        roundtrip: [
            ["isolation", x => (x.f0(8, 77), [x.f1(8), x.f2(8)])],
            ["copy", x => (x.f3(8, 8, 4), x.f2(8))],
            ["fill", x => (x.f6(100, 1, 4), x.f1(100))],
            ["grow", x => [x.f4(), x.f5(1), x.f4()]],
        ],
    });
}
// ---- 64-bit memories and tables ----
{
    const m = {
        types: [fn([I64, I32], []), fn([I64], [I32]), fn([], [I64]), fn([I64], [I64]), fn([I64, I32, I64], []), fn([], [I32])],
        memories: [[5, 1, 2]],
        tables: [[FUNCREF, 5, 2, 4]],
        elements: [[0, ...i64(0), END, ...vec([5])]],
        funcs: [
            [0, [...get(0), ...get(1), 0x36, 2, 0]],
            [1, [...get(0), 0x28, 2, 0]],
            [2, [0x3f, 0]],
            [3, [...get(0), 0x40, 0]],
            [4, [...get(0), ...get(1), ...get(2), 0xfc, 11, 0]],
            [5, [...i32(31)]],
            [1, [...get(0), 0x11, 5, 0]],
        ],
    };
    family("memory64 and table64", m, {
        rejected: [withBody(m, 1, [...i32(0), 0x28, 2, 0]), withBody(m, 6, [...i32(0), 0x11, 5, 0])],
        trapping: [
            ["load", x => x.f1(65533n)],
            ["far load", x => x.f1(1n << 40n)],
            ["wrapping offset", x => x.f1(-4n)],
            ["call", x => x.f6(1n << 32n)],
        ],
        roundtrip: [
            ["store", x => (x.f0(16n, 5), x.f1(16n))],
            ["fill", x => (x.f4(32n, 1, 4n), x.f1(32n))],
            ["grow", x => [x.f2(), x.f3(1n), x.f3(1n << 40n)]],
            ["call", x => x.f6(0n)],
        ],
    });
}
// ---- string builtins ----
{
    const STRING = [0x64, EXTERNREF];
    const B = "wasm:js-string";
    const m = {
        types: [
            fn([EXTERNREF], [I32]),
            fn([EXTERNREF, I32], [I32]),
            [0x60, 2, EXTERNREF, EXTERNREF, 1, ...STRING],
            [0x60, 1, I32, 1, ...STRING],
            fn([EXTERNREF, EXTERNREF], [I32]),
            [0x60, 0, 1, ...STRING],
        ],
        imports: [
            [B, "length", [0, 0]],
            [B, "charCodeAt", [0, 1]],
            [B, "concat", [0, 2]],
            [B, "fromCharCode", [0, 3]],
            [B, "equals", [0, 4]],
            ["s", "hello", [3, ...STRING, 0]],
        ],
        funcs: [
            [0, [...get(0), 0x10, 0]],
            [1, [...get(0), ...get(1), 0x10, 1]],
            [2, [...get(0), ...get(1), 0x10, 2]],
            [3, [...get(0), 0x10, 3]],
            [4, [...get(0), ...get(1), 0x10, 4]],
            [5, [0x23, 0]],
        ],
    };
    family("string builtins", m, {
        options: { builtins: ["js-string"], importedStringConstants: "s" },
        imports: () => ({}),
        rejected: [{ ...m, imports: [[B, "length", [0, 1]], ...m.imports.slice(1)] }],
        trapping: [
            ["not a string", x => x.f0(1)],
            ["null", x => x.f0(null)],
            ["index", x => x.f1("ab", 2)],
        ],
        roundtrip: [
            ["length", x => each(["", "abc", "\u{1f600}"], x.f0)],
            ["code", x => x.f1("ab", 1)],
            ["concat", x => x.f2("foo", "bar")],
            ["from", x => x.f3(65)],
            ["equals", x => [x.f4("a", "a"), x.f4("a", "b"), x.f4(null, null)]],
            ["constant", x => x.f5()],
        ],
    });
}
// ---- promise integration ----
{
    const m = {
        types: [fn([I32], [I32])],
        imports: [["m", "f", [0, 0]]],
        funcs: [[0, [...get(0), 0x10, 0, ...i32(1), 0x6a]]],
    };
    const settled = promise => {
        let out;
        promise.then(value => { out = value; }, error => { out = clean(error); });
        drainMicrotasks();
        return out;
    };
    family("promise integration", m, {
        imports: () => ({ m: { f: new WebAssembly.Suspending(async value => {
            if (value < 0) throw new RangeError("negative");
            return value * 2;
        }) } }),
        rejected: [{ ...m, imports: [["m", "f", [0, 7]]] }],
        trapping: [
            ["without promising", x => x.f0(1)],
            ["rejection", x => settled(WebAssembly.promising(x.f0)(-1))],
            ["not a function", () => new WebAssembly.Suspending(1)],
        ],
        roundtrip: [["suspend and resume", x => each([0, 21], v => settled(WebAssembly.promising(x.f0)(v)))]],
    });
}
