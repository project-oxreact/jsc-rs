// Exceptions that carry aggregates and i31 values, through wasm handlers and
// script, with collections in between.
const EXN = 0x69;
const def = {
    types: [STRUCT([[I32, 1]]), FT([[0x63, 0]], []), FT([], [I32]), FT([], []), FT([0x6c], []), FT([], [[0x63, 0]])],
    imports: [{ name: "gc", kind: 0, desc: [3] }],
    tags: [[0, 1], [0, 4]],
    funcs: [
        { type: 3, name: "raise", body: [0x41, 9, 0xfb, 0, 0, 0x08, 0] },
        { type: 2, name: "caught", body: [0x02, 0x63, 0, 0x1f, 0x40, 1, 0x00, 0, 0, 0x10, 1, 0x0b, 0x00, 0x0b, 0x10, 0, 0xfb, 2, 0, 0] },
        { type: 2, name: "rethrown", locals: [[1, EXN]], body: [0x02, 0x63, 0, 0x02, EXN, 0x1f, 0x40, 1, 0x03, 0, 0x10, 1, 0x0b, 0x00, 0x0b, 0x21, 0, 0x10, 0, 0x1f, 0x40, 1, 0x00, 0, 0, 0x20, 0, 0x0a, 0x0b, 0x00, 0x0b, 0xfb, 2, 0, 0] },
        { type: 2, name: "small", body: [0x02, 0x6c, 0x1f, 0x40, 1, 0x00, 1, 0, 0x41, 21, 0xfb, 28, 0x08, 1, 0x0b, 0x00, 0x0b, 0x10, 0, 0xfb, 29] },
        { type: 2, name: "fromscript", body: [0x02, 0x63, 0, 0x1f, 0x40, 1, 0x00, 0, 0, 0x10, 0, 0x0b, 0x00, 0x0b, 0xfb, 2, 0, 0] },
    ],
    exports: [[1, 120, 4, 0], [1, 121, 4, 1]],
};
let held = null;
const e = inst(def, { m: { gc: () => { gc(); const h = held; held = null; if (h) throw h; } } });
for (const n of ["caught", "rethrown", "small"]) t(n, () => e[n]());
// The legacy instructions cannot share a module with try_table.
const old = inst({
    types: def.types, imports: def.imports, tags: def.tags,
    funcs: [
        def.funcs[0],
        { type: 2, name: "legacy", body: [0x06, I32, 0x06, 0x40, 0x10, 1, 0x07, 0, 0x1a, 0x10, 0, 0x09, 0, 0x0b, 0x41, 1, 0x07, 0, 0xfb, 2, 0, 0, 0x0b] },
    ],
}, { m: { gc: () => gc() } });
t("legacy", () => old.legacy());
let thrown;
try { e.raise(); } catch (x) { thrown = x; }
t("is Exception", () => thrown instanceof WebAssembly.Exception);
t("is", () => thrown.is(e.x) + " " + thrown.is(e.y));
t("getArg", () => typeof thrown.getArg(e.x, 0));
gc();
t("thrown back", () => { held = thrown; return e.fromscript(); });
t("constructed", () => { held = new WebAssembly.Exception(e.x, [thrown.getArg(e.x, 0)]); thrown = null; gc(); return e.fromscript(); });
t("null payload", () => { held = new WebAssembly.Exception(e.x, [null]); return e.fromscript(); });
t("wrong payload", () => new WebAssembly.Exception(e.x, [{}]));
t("number payload", () => new WebAssembly.Exception(e.x, [1]));
t("i31 payload", () => new WebAssembly.Exception(e.y, [5]).getArg(e.y, 0));
