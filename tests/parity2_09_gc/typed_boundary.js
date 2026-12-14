// What script may put into, and take out of, typed references: exported
// globals and tables, parameters, results and imports.
const def = {
    types: [STRUCT([[I32, 1]]), FT([I32], [0x6d]), FT([], [I32]), ARRAY(I32, 1), FT([0x6b], [I32]), FT([[0x64, 0x6e]], [0x6e]), FT([0x6c], [0x6c])],
    funcs: [
        { type: 1, name: "make", body: [0x20, 0, 0xfb, 0, 0] },
        { type: 4, name: "read", body: [0x20, 0, 0xfb, 22, 0, 0xfb, 2, 0, 0] },
        { type: 5, name: "nonnull", body: [0x20, 0] },
        { type: 6, name: "small", body: [0x20, 0] },
    ],
    globals: [[0x6b, 1, 0xd0, 0x6b, 0x0b], [0x63, 0, 1, 0xd0, 0, 0x0b], [0x6c, 1, 0x41, 5, 0xfb, 28, 0x0b], [0x71, 0, 0xd0, 0x71, 0x0b]],
    tables: [[0x6d, 0, 2], [0x63, 0, 0, 1]],
    exports: [[1, 97, 3, 0], [1, 98, 3, 1], [1, 99, 3, 2], [1, 100, 3, 3], [1, 116, 1, 0], [1, 117, 1, 1]],
};
const e = inst(def);
const s = e.make(3), other = inst(def).make(4);
const values = [["null", null], ["undefined", undefined], ["number", 7], ["fraction", 1.5], ["wide", 2 ** 31], ["string", "x"], ["object", {}], ["struct", s], ["other", other], ["function", e.make]];
for (const [key, name] of [["a", "structref"], ["b", "typed"], ["c", "i31ref"], ["d", "nullref"]]) {
    for (const [what, v] of values) t(name + " global = " + what, () => { e[key].value = v; const g = e[key].value; return g === v ? "same" : String(g === null ? null : typeof g); });
}
for (const [key, name] of [["t", "eqref"], ["u", "typed"]]) {
    for (const [what, v] of values) t(name + " table set " + what, () => { e[key].set(0, v); const g = e[key].get(0); return g === v ? "same" : String(g === null ? null : typeof g); });
    t(name + " table grow", () => e[key].grow(1, e[key].get(0)));
}
for (const [what, v] of values) {
    t("param structref " + what, () => e.read(v));
    t("param nonnull any " + what, () => e.nonnull(v) === v);
    t("param i31ref " + what, () => e.small(v));
}
const importing = (ty, mut) => ({ types: [], imports: [{ name: "g", kind: 3, desc: [...[ty].flat(), mut] }] });
for (const [what, v] of values) t("import structref value " + what, () => { inst(importing(0x6b, 0), { m: { g: v } }); return "linked"; });
for (const [what, v] of values) t("import i31ref value " + what, () => { inst(importing(0x6c, 0), { m: { g: v } }); return "linked"; });
const global = (ty, mut) => inst({ types: def.types, globals: [[...[ty].flat(), mut, 0xd0, [ty].flat().at(-1), 0x0b]], exports: [[1, 103, 3, 0]] }).g;
for (const [from, want, mut] of [[0x6b, 0x6b, 0], [0x6b, 0x6d, 0], [0x6d, 0x6b, 0], [0x6b, 0x6d, 1], [0x6b, 0x6b, 1], [0x70, 0x6e, 0], [0x71, 0x6b, 0]])
    t("import global " + from + " as " + want + " mut " + mut, () => { inst(importing(want, mut), { m: { g: global(from, mut) } }); return "linked"; });
t("Global eqref", () => typeof new WebAssembly.Global({ value: "eqref" }).value);
t("Global structref", () => new WebAssembly.Global({ value: "structref" }));
t("Table anyref", () => new WebAssembly.Table({ element: "anyref", initial: 1 }));
