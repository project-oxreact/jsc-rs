// An exception whose payload is another exception reference: thrown, caught,
// thrown again from the payload, across collections and out to script.
const EXN = 0x69;
const def = {
    types: [FT([I32], []), FT([EXN], []), FT([I32], [I32]), FT([], []), FT([], [EXN]), FT([I32], [EXN]), FT([I32], [I32, EXN])],
    imports: [{ name: "pause", kind: 0, desc: [3] }],
    tags: [[0, 0], [0, 1]],
    funcs: [
        // A reference to a new exception of tag 0 with this value.
        { type: 5, body: [0x02, EXN, 0x1f, 0x40, 1, 0x03, 0, 0x20, 0, 0x08, 0, 0x0b, 0x00, 0x0b] },
        // Wraps it in one of tag 1.
        { type: 0, name: "wrap", body: [0x20, 0, 0x10, 1, 0x08, 1] },
        { type: 2, name: "unwrap", locals: [[1, EXN]], body: [0x02, EXN, 0x1f, 0x40, 1, 0x00, 1, 0, 0x20, 0, 0x10, 2, 0x0b, 0x00, 0x0b, 0x21, 1, 0x10, 0, 0x02, I32, 0x1f, 0x40, 1, 0x00, 0, 0, 0x20, 1, 0x0a, 0x0b, 0x00, 0x0b] },
        { type: 2, name: "nullPayload", body: [0x02, EXN, 0x1f, 0x40, 1, 0x00, 1, 0, 0xd0, EXN, 0x08, 1, 0x0b, 0x00, 0x0b, 0xd1] },
    ],
    exports: [[1, 97, 4, 0], [1, 98, 4, 1]],
};
const e = inst(def, { m: { pause: () => gc() } });
t("unwrap", () => e.unwrap(12));
t("unwrap again", () => e.unwrap(13));
t("null payload", () => e.nullPayload(0));
let x;
try { e.wrap(21); } catch (error) { x = error; }
gc();
t("is", () => [x.is(e.a), x.is(e.b)].join());
t("getArg", () => x.getArg(e.b, 0));
t("construct", () => new WebAssembly.Exception(e.b, [x]));
t("construct null", () => new WebAssembly.Exception(e.b, [null]));
t("still running", () => e.unwrap(14));
// A reference to a thrown script value, null included, stays a reference
// when it travels as a payload.
const s = inst({
    types: [FT([], []), FT([EXN], []), FT([], [I32])],
    imports: [{ name: "raise", kind: 0, desc: [0] }, { name: "pause", kind: 0, desc: [0] }],
    tags: [[0, 1]],
    funcs: [
        { type: 0, name: "carry", locals: [[1, EXN]], body: [0x02, EXN, 0x1f, 0x40, 1, 0x00, 0, 0, 0x02, EXN, 0x1f, 0x40, 1, 0x03, 0, 0x10, 0, 0x0b, 0x00, 0x0b, 0x08, 0, 0x0b, 0x00, 0x0b, 0x21, 0, 0x10, 1, 0x20, 0, 0x0a] },
    ],
}, { m: { raise: () => { throw next; }, pause: () => gc() } });
let next;
for (const [name, value] of [["null", null], ["undefined", undefined], ["number", 3], ["string", "kept" + 1], ["error", new Error("kept")]]) {
    t("carried " + name, () => { next = value; try { s.carry(); } catch (error) { return error === value ? "same" : "other " + error; } return "returned"; });
}
// What script reads out of a payload that is an exception reference.
const q = inst({
    types: [FT([], []), FT([EXN], [])],
    imports: [{ name: "raise", kind: 0, desc: [0] }],
    tags: [[0, 1]],
    exports: [[1, 98, 4, 0]],
    funcs: [
        { type: 0, name: "carry", body: [0x02, EXN, 0x1f, 0x40, 1, 0x03, 0, 0x10, 0, 0x0b, 0x00, 0x0b, 0x08, 0] },
        { type: 0, name: "carryNull", body: [0xd0, EXN, 0x08, 0] },
    ],
}, { m: { raise: () => { throw next; } } });
const read = () => { try { q.carry(); } catch (error) { return error.getArg(q.b, 0); } };
for (const [name, value] of [["null", null], ["undefined", undefined], ["number", 3], ["object", { n: 1 }]]) {
    next = value;
    t("read " + name, () => { const w = read(); gc(); return [w.is(WebAssembly.JSTag), w.is(q.b), w.getArg(WebAssembly.JSTag, 0) === value].join(); });
}
t("read an exception", () => { try { e.wrap(5); } catch (error) { const w = error.getArg(e.b, 0); return [w.is(e.a), w.getArg(e.a, 0), w === error.getArg(e.b, 0)].join(); } });
t("read null", () => { try { q.carryNull(); } catch (error) { return String(error.getArg(q.b, 0)); } });
const r = inst({ types: [FT([[0x64, 0x69]], [])], tags: [[0, 0]], exports: [[1, 116, 4, 0]] });
t("construct a non-null", () => new WebAssembly.Exception(r.t, [null]));
// A tag of exception references links only as one.
for (const [name, type] of [["exnref", EXN], ["externref", 0x6f], ["i64", I64]]) {
    t("import the tag as " + name, () => { inst({ types: [FT([type], [])], imports: [{ name: "t", kind: 4, desc: [0, 0] }] }, { m: { t: e.b } }); return "linked"; });
}
const handmade = new WebAssembly.Tag({ parameters: ["externref"] });
t("import a script tag as exnref", () => { inst({ types: [FT([EXN], [])], imports: [{ name: "t", kind: 4, desc: [0, 0] }] }, { m: { t: handmade } }); return "linked"; });
