const V = 0x7b;
const c = (a,b=0) => [0xfd, 0x0c, a,0,0,0, 0,0,0,0, b,0,0,0, 0,0,0,0];
const lane = (n) => [0xfd, 0x1d, n]; // i64x2.extract_lane
const def = { types: [FT([], [I64]), FT([], [])], globals: [[V, 1, ...c(5,6), 0x0b], [V, 0, ...c(7,8), 0x0b]],
  funcs: [
    { type: 0, name: "lo", body: [0x23, 0, ...lane(0)] },
    { type: 0, name: "hi", body: [0x23, 0, ...lane(1)] },
    { type: 0, name: "lo1", body: [0x23, 1, ...lane(0)] },
    { type: 0, name: "hi1", body: [0x23, 1, ...lane(1)] },
    { type: 1, name: "set", body: [...c(9,10), 0x24, 0] },
    { type: 0, name: "drop", body: [0x42, 3, 0x23, 0, 0x1a] },
  ], exports: [[...[1,103], 3, 0], [...[1,104], 3, 1]] };
const e = inst(def);
const all = () => [e.lo(), e.hi(), e.lo1(), e.hi1(), e.drop()].join();
t("init", all); e.set(); t("set", all);
const g = e.g, h = e.h;
t("typeof", () => typeof g);
t("value", () => g.value);
t("set value", () => { g.value = 1; return "ok"; });
t("set h", () => { h.value = 1; return "ok"; });
t("valueOf", () => g.valueOf());
t("toString", () => Object.prototype.toString.call(g));
t("new v128", () => new WebAssembly.Global({ value: "v128" }));
t("new v128 init", () => new WebAssembly.Global({ value: "v128", mutable: true }, 1));
const imp = (mut) => ({ types: [FT([], [I64])], imports: [{ name: "g", kind: 3, desc: [V, mut] }], funcs: [{ type: 0, name: "lo", body: [0x23, 0, ...lane(0)] }] });
t("import same", () => inst(imp(1), { m: { g } }).lo());
e.set(); t("import shared", () => inst(imp(1), { m: { g } }).lo());
t("import const", () => inst(imp(0), { m: { g: h } }).lo());
t("import mutability", () => inst(imp(0), { m: { g } }).lo());
t("import number", () => inst(imp(0), { m: { g: 1 } }).lo());
t("import bigint", () => inst(imp(0), { m: { g: 1n } }).lo());
t("import i64 global", () => inst(imp(0), { m: { g: new WebAssembly.Global({ value: "i64" }) } }).lo());
t("import mutable v128 as i64", () => inst({ types: [], imports: [{ name: "g", kind: 3, desc: [I64, 1] }] }, { m: { g } }));
const ext = { types: [FT([], [I64])], imports: [{ name: "g", kind: 3, desc: [V, 0] }], globals: [[V, 0, 0x23, 0, 0x0b]], funcs: [{ type: 0, name: "hi", body: [0x23, 1, ...lane(1)] }] };
t("init from import", () => inst(ext, { m: { g: h } }).hi());
