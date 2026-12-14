// v128 locals and block results. Locals: defaults, get/set/tee, slot numbering beside scalar locals,
// drop, select, loops and calls, then the rejected programs.
function leb(n) { const o = []; do { let b = n % 128; n = Math.floor(n / 128); o.push(n ? b | 128 : b); } while (n); return o; }
const section = (id, body) => [id, ...leb(body.length), ...body];
// Functions of type (i32) -> i32. Each is [localGroups, instructions]; the
// last one is exported as "f".
function build(...functions) {
    const codes = functions.flatMap(([groups, body]) => {
        const code = [...leb(groups.length), ...groups.flatMap(([n, t]) => [...leb(n), t]), ...body, 0x0b];
        return [...leb(code.length), ...code];
    });
    return new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0,
        ...section(1, [1, 0x60, 1, 0x7f, 1, 0x7f]),
        ...section(3, [functions.length, ...functions.map(() => 0)]),
        ...section(5, [1, 1, 1, 1]),
        ...section(7, [1, 1, 102, 0, functions.length - 1]),
        ...section(10, [functions.length, ...codes])]);
}
const V = 0x7b, I32 = 0x7f, I64 = 0x7e;
const get = n => [0x20, n], set = n => [0x21, n], tee = n => [0x22, n];
const simd = op => [0xfd, ...leb(op)];
const splat = simd(0x11), add = simd(0xae), lane = n => [...simd(0x1b), n];
const konst = (...w) => [...simd(0x0c), ...w.flatMap(x => [x & 255, x >>> 8 & 255, x >>> 16 & 255, x >>> 24])];
const lanes = local => [...get(local), ...lane(0), ...get(local), ...lane(1), 0x6a, ...get(local), ...lane(2), 0x6a, ...get(local), ...lane(3), 0x6a];
function run(name, groups, body, args = [5], ...callees) {
    let out;
    try {
        const f = new WebAssembly.Instance(new WebAssembly.Module(build(...callees, [groups, body]))).exports.f;
        out = args.map(a => f(a)).join();
    } catch (e) { out = e.constructor.name + ": " + e.message.replace(/ \(evaluating.*/, ""); }
    print(name + ": " + out);
}
run("default zero", [[1, V]], lanes(1));
run("set then get", [[1, V]], [...konst(1, 2, 3, 4), ...set(1), ...lanes(1)]);
run("tee keeps the operand", [[1, V]], [...konst(1, 2, 3, 4), ...tee(1), ...lane(3), ...get(1), ...lane(0), 0x6a]);
run("parameter into vector local", [[1, V]], [...get(0), ...splat, ...set(1), ...lanes(1)], [5, -1, 0x40000000]);
// Locals: 1,2 v128; 3 i32; 4 v128; 5 i64.
const mixed = [[2, V], [1, I32], [1, V], [1, I64]];
run("slots beside scalars", mixed, [...konst(1, 2, 3, 4), ...set(1), ...konst(10, 20, 30, 40), ...set(2), 0x41, 7, ...set(3), ...konst(100, 200, 300, 400), ...set(4), 0x42, 9, ...set(5),
    ...lanes(1), ...lanes(2), 0x6a, ...lanes(4), 0x6a, ...get(3), 0x6a, ...get(5), 0xa7, 0x6a]);
run("high half survives", [[1, V], [1, I32]], [...konst(0, 0, 0, 0x7fffffff), ...set(1), 0x41, 1, ...set(2), ...get(1), ...lane(3)]);
run("select of locals", [[2, V]], [...konst(1, 1, 1, 1), ...set(1), ...konst(2, 2, 2, 2), ...set(2), ...get(1), ...get(2), ...get(0), 0x1b, ...lane(2)], [1, 0]);
run("drop of a local", [[1, V]], [...get(0), ...get(1), 0x1a]);
// for (i = n; i; --i) acc += splat(i)
run("loop accumulates", [[1, V]], [0x02, 0x40, 0x03, 0x40, ...get(0), 0x45, 0x0d, 1,
    ...get(1), ...get(0), ...splat, ...add, ...set(1), ...get(0), 0x41, 1, 0x6b, ...set(0), 0x0c, 0,
    0x0b, 0x0b, ...get(1), ...lane(0)], [10, 0, 1000]);
run("vector local under a call", [[1, V]], [...konst(3, 3, 3, 3), ...set(1), ...get(1), ...get(0), 0x10, 0, 0x1a, ...lane(1)], [5], [[[1, V]], [...konst(9, 9, 9, 9), ...set(1), ...get(0)]]);
run("each call starts at zero", [[1, V]], [0x41, 1, 0x10, 0, 0x1a, 0x41, 0, 0x10, 0], [5], [[[1, V]], [...get(0), 0x04, 0x40, ...konst(8, 8, 8, 8), ...set(1), 0x0b, ...lanes(1)]]);
run("load and store", [[1, V]], [0x41, 0, ...konst(4, 3, 2, 1), 0xfd, 0x0b, 4, 0, 0x41, 0, 0xfd, 0x00, 4, 0, ...set(1), 0x41, 16, ...get(1), 0xfd, 0x0b, 4, 0, 0x41, 16, 0x28, 2, 0]);
run("dead local code", [[1, V]], [...get(0), 0x0f, ...get(1), ...set(1), ...get(1), ...tee(1), 0x1a]);
const far = leb(49999);
run("last of the vector locals", [[49999, V]], [...konst(6, 0, 0, 0), 0x21, ...far, 0x20, ...far, ...lane(0)]);
run("too many vector locals", [[50000, V]], get(0));
// `v128` as a block type. A later `drop` or `select` must still see one vector.
const block = (...inner) => [0x02, V, ...inner, 0x0b];
const ifv = (then, other) => [0x04, V, ...then, 0x05, ...other, 0x0b];
const one = konst(1, 2, 3, 4), two = konst(5, 6, 7, 8);
run("block result", [], [...block(...one), ...lane(3)]);
run("block result dropped", [], [...get(0), ...block(...one), 0x1a]);
run("block result selected", [], [...block(...one), ...block(...two), ...get(0), 0x1b, ...lane(2)], [1, 0]);
run("if result", [], [...get(0), ...ifv(one, two), ...lane(0)], [1, 0]);
run("loop result", [], [0x03, V, ...one, 0x0b, ...lane(1)]);
run("br_if keeps the vector", [], [...block(...two, ...one, ...get(0), 0x0d, 0, 0x1a), ...lane(0)], [1, 0]);
run("br out of nested blocks", [], [...block(0x41, 9, ...block(...one, 0x0c, 1), 0x1a, 0x1a, ...two), ...lane(0)]);
run("br_table of vectors", [], [...block(...block(...one, ...get(0), 0x0e, 1, 0, 1), ...two, ...add), ...lane(0)], [0, 1, 9]);
run("dead block end", [], [...block(0x00), 0x1a, ...get(0)]);
run("block opened in dead code", [], [...get(0), 0x0f, ...block(...one), 0x1a]);
run("block result into a local", [[1, V]], [...block(...two), ...set(1), ...lanes(1)]);
run("vector under a block", [], [...one, 0x02, 0x40, ...two, 0x1a, 0x0b, ...lane(2)]);
run("block result type error", [], [...block(...get(0)), 0x1a, ...get(0)]);
run("else arm after a vector arm", [], [...get(0), 0x04, V, ...one, 0x05, ...get(0), 0x1a, ...two, 0x0b, ...lane(1)], [1, 0]);
run("else arm drops a scalar", [], [...get(0), 0x04, 0x40, ...one, 0x1a, 0x05, ...get(0), ...get(0), 0x1a, 0x1a, 0x0b, ...get(0)], [1, 0]);
run("try result", [], [0x06, V, ...one, 0x19, ...two, 0x0b, ...lane(2)]);
run("catch_all drops a scalar", [], [0x06, 0x40, ...one, 0x1a, 0x19, ...get(0), ...get(0), 0x1a, 0x1a, 0x0b, ...get(0)]);
run("try_table result", [], [0x1f, V, 0x00, ...two, 0x0b, ...lane(3)]);
run("if without else", [], [...get(0), 0x04, V, ...one, 0x0b, 0x1a, ...get(0)]);
// Rejected.
run("i32 into vector local", [[1, V]], [...get(0), ...set(1), ...get(0)]);
run("vector into i32 local", [[1, I32]], [...konst(0, 0, 0, 0), ...set(1), ...get(0)]);
run("vector local as i32 operand", [[1, V]], [...get(1), ...get(0), 0x6a]);
run("tee of wrong type", [[1, V]], [...get(0), ...tee(1)]);
run("unknown local", [[1, V]], [...get(2), 0x1a, ...get(0)]);
