const AI = [ARRAY(I32, 1)];
const T = [STRUCT([[I32, 1], [0x78, 1]]), ARRAY(I32, 1), ARRAY(0x78, 1), ARRAY(0x70, 1),
    FT([], [I32]), FT([I32], [I32]), FT([0x6d], [I32]), FT([0x6c], [I32]), FT([0x6f], [I32]), FT([], [0x6e]), FT([0x6b], [I32]), FT([0x71], [I32]), FT([[0x63, 0]], [I32]), FT([0x6e], [0x6e]), FT([], [[0x64,0]])];
const e = inst({ types: T, datacount: 1, data: [[1, 8, 1, 0, 0, 0, 2, 0, 0, 0]], elements: [[1, 0, 1, ...leb(0)]], funcs: [
    { type: 4, name: "sget_null", body: [0xd0, 0, 0xfb, 2, 0, 0] },
    { type: 4, name: "sset_null", body: [0xd0, 0, 0x41, 0, 0xfb, 5, 0, 0, 0x41, 0] },
    { type: 5, name: "aget", body: [0x41, 2, 0xfb, 7, 1, 0x20, 0, 0xfb, 11, 1] },
    { type: 5, name: "aset", body: [0x41, 2, 0xfb, 7, 1, 0x20, 0, 0x41, 1, 0xfb, 14, 1, 0x41, 0] },
    { type: 4, name: "aget_null", body: [0xd0, 1, 0x41, 0, 0xfb, 11, 1] },
    { type: 4, name: "alen_null", body: [0xd0, 1, 0xfb, 15] },
    { type: 5, name: "afill", body: [0x41, 2, 0xfb, 7, 1, 0x20, 0, 0x41, 7, 0x41, 1, 0xfb, 16, 1, 0x41, 0] },
    { type: 4, name: "afill_null", body: [0xd0, 1, 0x41, 0, 0x41, 0, 0x41, 0, 0xfb, 16, 1, 0x41, 0] },
    { type: 5, name: "acopy", body: [0x41, 2, 0xfb, 7, 1, 0x20, 0, 0x41, 2, 0xfb, 7, 1, 0x41, 0, 0x41, 1, 0xfb, 17, 1, 1, 0x41, 0] },
    { type: 5, name: "anew", body: [0x20, 0, 0xfb, 7, 1, 0xfb, 15] },
    { type: 5, name: "newdata", body: [0x20, 0, 0x41, 2, 0xfb, 9, 1, 0, 0x41, 1, 0xfb, 11, 1] },
    { type: 5, name: "newelem", body: [0x41, 0, 0x20, 0, 0xfb, 10, 3, 0, 0xfb, 15] },
    { type: 5, name: "initdata_null", body: [0xd0, 1, 0x41, 0, 0x41, 0, 0x20, 0, 0xfb, 18, 1, 0, 0x41, 0] },
    { type: 5, name: "initelem_null", body: [0xd0, 3, 0x41, 0, 0x41, 0, 0x20, 0, 0xfb, 19, 3, 0, 0x41, 0] },
    { type: 5, name: "initdata", body: [0x41, 2, 0xfb, 7, 1, 0x41, 0, 0x20, 0, 0x41, 2, 0xfb, 18, 1, 0, 0x41, 0] },
    { type: 5, name: "initelem", body: [0x41, 2, 0xfb, 7, 3, 0x20, 0, 0x41, 0, 0x41, 1, 0xfb, 19, 3, 0, 0x41, 0] },
    { type: 4, name: "i31null", body: [0xd0, 0x6c, 0xfb, 0x1d] },
    { type: 4, name: "cast_null", body: [0xd0, 0x6e, 0xfb, 22, 0x6c, 0xfb, 0x1d] },
    { type: 4, name: "cast_fail", body: [0xfb, 1, 0, 0xfb, 22, 0x6c, 0xfb, 0x1d] },
    { type: 4, name: "asnonnull", body: [0xd0, 0x6e, 0xd4, 0x1a, 0x41, 0] },
    { type: 6, name: "eqref", body: [0x20, 0, 0xd1] },
    { type: 7, name: "i31", body: [0x20, 0, 0xfb, 0x1d] },
    { type: 8, name: "any_i31", body: [0x20, 0, 0xfb, 26, 0xfb, 20, 0x6c] },
    { type: 8, name: "any_eq", body: [0x20, 0, 0xfb, 26, 0xfb, 20, 0x6d] },
    { type: 9, name: "mk", body: [0x41, 5, 0x41, 0xc8, 0x01, 0xfb, 0, 0] },
    { type: 9, name: "mka", body: [0x41, 2, 0xfb, 7, 1] },
    { type: 9, name: "mki", body: [0x41, 0x7f, 0xfb, 0x1c] },
    { type: 10, name: "structref", body: [0x20, 0, 0xd1] },
    { type: 11, name: "nullref", body: [0x20, 0, 0xd1] },
    { type: 12, name: "styped", body: [0x20, 0, 0xfb, 2, 0, 0] },
    { type: 13, name: "idany", body: [0x20, 0] },
    { type: 14, name: "nonnull", body: [0xfb, 1, 0] },
] });
for (const n of ["sget_null", "sset_null", "aget_null", "alen_null", "afill_null", "i31null", "cast_null", "cast_fail", "asnonnull"]) t(n, () => e[n]());
for (const n of ["aget", "aset", "afill", "acopy", "newdata", "newelem", "initdata_null", "initelem_null", "initdata", "initelem"]) for (const a of [0, 1, 2, 3, -1]) t(n + " " + a, () => e[n](a));
for (const a of [-1, 0x3fffffff, 0x40000000]) t("anew " + a, () => e.anew(a));
const s = e.mk(), arr = e.mka();
t("typeof", () => typeof s); t("proto", () => Object.getPrototypeOf(s)); t("keys", () => Object.keys(s).length + "," + Reflect.ownKeys(s).length); t("get x", () => s.x); t("get 0", () => arr[0]); t("len", () => arr.length);
t("set x", () => { s.x = 1; return "ok"; }); t("sloppy define", () => Object.defineProperty(s, "x", { value: 1 })); t("delete", () => delete s.x); t("isExtensible", () => Object.isExtensible(s)); t("prevent", () => { Object.preventExtensions(s); return "ok"; }); t("setproto", () => Object.setPrototypeOf(s, {})); t("setproto null", () => Reflect.setPrototypeOf(s, null));
t("string", () => String(s)); t("toString", () => Object.prototype.toString.call(s)); t("json", () => JSON.stringify(s)); t("in", () => "x" in s); t("sym", () => s[Symbol.toPrimitive]); t("add", () => s + 1); t("num", () => +s); t("eq", () => s === s); t("map", () => new Map([[s, 1]]).get(s)); t("weak", () => new WeakMap([[s, 1]]).get(s)); t("same", () => e.idany(s) === s);
t("freeze", () => Object.freeze(s)); t("isFrozen", () => Object.isFrozen(s)); t("assign", () => Object.assign({}, s)); t("spread", () => Object.keys({ ...s }).length); t("forin", () => { let n = 0; for (const k in s) n++; return n; });
for (const v of [null, undefined, 0, 5, -0, 5.5, 1073741823, 1073741824, -1073741824, -1073741825, NaN, "x", {}, s, arr, e.mki(), () => 1, e.eqref, Symbol.iterator, 1n]) {
    const d = typeof v === "symbol" ? "sym" : typeof v === "function" ? "fn" : v === s ? "struct" : v === arr ? "array" : Object.is(v, -0) ? "-0" : typeof v === "object" ? String(v === null ? null : "obj") : String(v);
    for (const n of ["eqref", "i31", "any_i31", "any_eq", "structref", "nullref", "styped"]) t(n + "(" + d + ")", () => e[n](v));
    t("idany(" + d + ")", () => Object.is(e.idany(v), v));
}
t("mki", () => e.mki()); t("nonnull", () => typeof e.nonnull());
