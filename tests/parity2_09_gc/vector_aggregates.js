// `v128` in arrays, in exception payloads and against shared memory, none of
// which script can read, and what script is told when it tries.
const V = k => [0xfd, 0x0c, k, 0, 0, 0, k + 1, 0, 0, 0, k + 2, 0, 0, 0, k + 3, 0, 0, 0];
const lane = n => [0xfd, 0x1b, n];
const def = {
    types: [ARRAY(V128, 1), FT([I32], [I32]), FT([V128], []), FT([], []), FT([], [I32])],
    imports: [{ name: "host", kind: 0, desc: [3] }, { name: "mem", kind: 2, desc: [3, 1, 3] }],
    tags: [[0, 2]],
    funcs: [
        { type: 1, name: "filled", body: [...V(10), 0x41, 3, 0xfb, 6, 0, 0x20, 0, 0xfb, 11, 0, ...lane(2)] },
        { type: 1, name: "fixed", body: [...V(1), ...V(5), 0xfb, 8, 0, 2, 0x20, 0, 0xfb, 11, 0, ...lane(0)] },
        { type: 1, name: "set", locals: [[1, 0x63, 0]], body: [0x41, 2, 0xfb, 7, 0, 0x22, 1, 0x20, 0, ...V(7), 0xfb, 14, 0, 0x20, 1, 0x20, 0, 0xfb, 11, 0, ...lane(3)] },
        { type: 1, name: "data", body: [0x41, 0, 0x41, 2, 0xfb, 9, 0, 0, 0x20, 0, 0xfb, 11, 0, ...lane(1)] },
        { type: 3, name: "raise", body: [...V(40), 0x08, 0] },
        { type: 4, name: "caught", body: [0x02, V128, 0x1f, 0x40, 1, 0x00, 0, 0, 0x10, 5, 0x0b, 0x00, 0x0b, ...lane(3)] },
        { type: 4, name: "scriptThrows", body: [0x02, V128, 0x1f, 0x40, 1, 0x00, 0, 0, 0x10, 0, 0x0b, 0x00, 0x0b, ...lane(3)] },
        { type: 1, name: "shared", body: [0x20, 0, ...V(20), 0xfd, 0x0b, 4, 0, 0x20, 0, 0xfe, 0x10, 2, 4] },
        { type: 1, name: "grown", body: [0x41, 1, 0x40, 0, 0x1a, 0x20, 0, 0xfd, 0x00, 4, 0, ...lane(0)] },
    ],
    datacount: 1,
    data: [[1, 32, ...Array.from({ length: 32 }, (_, i) => i)]],
    exports: [[1, 116, 4, 0]],
};
const memory = new WebAssembly.Memory({ initial: 1, maximum: 3, shared: true });
let thrown = null;
const e = inst(def, { m: { host: () => { if (thrown) throw thrown; }, mem: memory } });
for (const a of [0, 2, 3]) t("filled" + a, () => e.filled(a));
for (const a of [0, 1]) t("fixed" + a, () => e.fixed(a));
for (const a of [0, 2]) t("set" + a, () => e.set(a));
for (const a of [0, 1, 2]) t("data" + a, () => e.data(a));
t("caught", () => e.caught());
let x;
try { e.raise(); } catch (error) { x = error; }
t("is", () => x.is(e.t));
t("getArg", () => x.getArg(e.t, 0));
t("construct", () => new WebAssembly.Exception(e.t, [1]));
t("back into wasm", () => { thrown = x; return e.scriptThrows(); });
t("shared store", () => e.shared(64) + " " + new Int32Array(memory.buffer)[17]);
t("misaligned atomic after store", () => e.shared(2));
t("new page", () => e.grown(65536) + " " + memory.buffer.byteLength);
