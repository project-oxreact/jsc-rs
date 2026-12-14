// Memory growth and what it detaches, re-entry from an import, traps through
// nested frames, and values that only a suspended frame holds while script
// collects.
const i32 = v => [0x41, ...sleb(v)];
const EXTERN = 0x6f, FUNC = 0x70, EXN = 0x69;
const def = {
    types: [
        FT([I32], [I32]), FT([], []), FT([EXTERN, FUNC, I32], [EXTERN, I32]), FT([I32, I32], []), FT([], [I32]), FT([I32], []),
        STRUCT([[I32, 1], [[0x63, 6], 1]]), FT([EXTERN], [EXTERN]),
    ],
    imports: [{ name: "host", kind: 0, desc: [0] }, { name: "pause", kind: 0, desc: [1] }],
    memory: [[1, 1, 5]],
    globals: [[I32, 1, 0x41, 0, 0x0b]],
    tags: [[0, 5]],
    funcs: [
        { type: 0, name: "grow", body: [0x20, 0, 0x40, 0] },
        { type: 4, name: "size", body: [0x3f, 0] },
        { type: 3, name: "store", body: [0x20, 0, 0x20, 1, 0x36, 2, 0] },
        { type: 0, name: "load", body: [0x20, 0, 0x28, 2, 0] },
        // Writes, calls out, then reads the same address and one past the
        // size it saw on entry.
        { type: 0, name: "across", body: [...i32(0), 0x20, 0, 0x36, 2, 0, 0x20, 0, 0x10, 0, 0x1a, ...i32(0), 0x28, 2, 0, ...i32(65536), 0x28, 2, 0, 0x6a] },
        // Counts the depth in a global and recurses through script.
        { type: 0, name: "down", body: [0x23, 0, ...i32(1), 0x6a, 0x24, 0, 0x20, 0, 0x45, 0x04, I32, 0x23, 0, 0x05, 0x20, 0, 0x10, 0, 0x0b] },
        { type: 4, name: "depth", body: [0x23, 0] },
        { type: 0, name: "thenTrap", body: [...i32(4), 0x20, 0, 0x36, 2, 0, 0x20, 0, 0x10, 0, 0x1a, 0x00] },
        // Holds an externref, a funcref and a struct over a collection.
        { type: 2, name: "hold", locals: [[1, 0x63, 6]], body: [0x20, 2, 0xd0, 6, 0xfb, 0, 6, 0x21, 3, 0x20, 0, 0x20, 1, ...i32(0), 0x25, 0, 0x1a, 0x10, 1, 0x1a, 0x20, 3, 0xfb, 2, 6, 0] },
        { type: 7, name: "stacked", body: [0x20, 0, 0x10, 1] },
        // An exception reference in a local over a collection, thrown again.
        { type: 0, name: "exnheld", locals: [[1, EXN]], body: [0x02, I32, 0x02, EXN, 0x1f, 0x40, 1, 0x03, 0, 0x20, 0, 0x08, 0, 0x0b, 0x00, 0x0b, 0x21, 1, 0x10, 1, 0x1f, 0x40, 1, 0x00, 0, 0, 0x20, 1, 0x0a, 0x0b, 0x00, 0x0b] },
        // A trap inside a handler is not caught by catch_all.
        { type: 0, name: "trapcatch", body: [0x02, 0x40, 0x1f, 0x7f, 1, 0x02, 0, ...i32(1), 0x20, 0, 0x6d, 0x0b, 0x0f, 0x0b, ...i32(-7)] },
        { type: 0, name: "calltrap", body: [0x02, 0x40, 0x1f, 0x7f, 1, 0x02, 0, 0x20, 0, 0x10, 0, 0x0b, 0x0f, 0x0b, ...i32(-7)] },
    ],
    tables: [[FUNC, 0, 2]],
};
let inside = x => x;
let paused = () => gc();
const e = inst(def, { m: { host: x => inside(x), pause: () => paused() } });
const exported = inst({ types: def.types, memory: [[1, 1, 5]], exports: [[1, 109, 2, 0]], funcs: [{ type: 0, name: "g", body: [0x20, 0, 0x40, 0] }] });
const show = (b, v) => b.byteLength + " " + v.length + " " + v[0] + " " + b.detached;
let b = exported.m.buffer, v = new Uint8Array(b);
v[0] = 3;
t("before", () => show(b, v));
t("instruction grow 0", () => exported.g(0) + " " + show(b, v) + " " + (exported.m.buffer === b));
b = exported.m.buffer; v = new Uint8Array(b);
t("instruction grow 1", () => exported.g(1) + " " + show(b, v) + " " + exported.m.buffer.byteLength);
b = exported.m.buffer; v = new Uint8Array(b);
t("instruction grow too far", () => exported.g(100) + " " + show(b, v) + " " + (exported.m.buffer === b));
t("method grow 0", () => exported.m.grow(0) + " " + show(b, v));
b = exported.m.buffer; v = new Uint8Array(b);
const d = new DataView(b);
t("method grow 1", () => exported.m.grow(1) + " " + show(b, v));
t("method grow too far", () => exported.m.grow(100));
t("detached element", () => v[0]);
t("detached write", () => { v[0] = 1; return v[0]; });
t("detached fill", () => v.fill(1));
t("detached subarray", () => v.subarray(0, 1));
t("detached set", () => v.set([1]));
t("detached DataView get", () => d.getUint8(0));
t("detached DataView length", () => d.byteLength);
t("detached slice", () => b.slice(0, 1));
t("detached Atomics", () => Atomics.load(v, 0));
t("new view over detached", () => new Uint8Array(b));
for (const n of ["transfer", "transferToFixedLength"]) t(n + " a memory buffer", () => exported.m.buffer[n]());
t("resize a memory buffer", () => exported.m.buffer.resize(10));
t("detach by grow during sort", () => { const a = new Uint8Array(exported.m.buffer, 0, 4); a.sort(() => { exported.m.grow(0); return 1; }); return a.length; });
t("detach by grow during map", () => { const a = new Uint8Array(exported.m.buffer, 0, 3); return a.map(x => (exported.m.grow(0), x + 1)).join(); });
t("detach in an index conversion", () => { const a = new Uint8Array(exported.m.buffer); a[{ toString() { exported.m.grow(0); return "0"; } }] = 1; return a.length; });
t("detach in a value conversion", () => { const a = new Uint8Array(exported.m.buffer); a[0] = { valueOf() { exported.m.grow(0); return 1; } }; return a.length + " " + new Uint8Array(exported.m.buffer)[0]; });
t("resizable", () => {
    const r = exported.m.toResizableBuffer(), a = new Uint8Array(r), before = [r.resizable, r.byteLength, r.maxByteLength];
    exported.g(1);
    return before + " " + [r.byteLength, a.length, r.detached, exported.m.buffer === r];
});
t("fixed again", () => { const r = exported.m.buffer, f = exported.m.toFixedLengthBuffer(); return [r.detached, f.resizable, f.byteLength, exported.m.buffer === f]; });

t("grow inside import", () => { inside = x => (e.grow(1), e.store(65536, 100), x); return e.across(5); });
t("size", () => e.size());
t("reentry", () => { inside = x => e.down(x - 1); return e.down(20) + " " + e.depth(); });
t("reentry trap", () => { inside = x => x === 1 ? e.load(-1) : e.down(x - 1); try { e.down(5); } catch (x) { return x.message + " " + e.depth(); } });
t("reentry throw identity", () => { const thrown = {}; inside = x => { if (x === 1) throw thrown; return e.down(x - 1); }; try { e.down(3); } catch (x) { return x === thrown; } });
t("trap after import", () => { inside = x => x; try { e.thenTrap(9); } catch (x) { return x.message + " " + e.load(4); } });
t("unbounded reentry", () => { inside = x => e.down(x); try { e.down(1); } catch (x) { return x.constructor.name + " " + x.message; } });
t("after unbounded reentry", () => { inside = x => x; return e.load(4); });

const churn = () => { for (let i = 0; i < 2000; ++i) ({ i, a: [i] }); gc(); };
t("externref result held", () => { paused = churn; return e.stacked({ tag: "kept" + 1 }).tag; });
t("locals held", () => { paused = churn; const r = e.hold({ tag: "kept" + 2 }, e.size, 42); return r[0].tag + " " + r[1]; });
t("locals held through reentry", () => { let n = 0; paused = () => { churn(); if (n++ < 3) e.hold({ n }, null, n); churn(); }; const r = e.hold({ tag: "outer" }, null, 7); return r[0].tag + " " + r[1]; });
t("exnref held", () => { paused = churn; return e.exnheld(31); });
t("unwound through a collection", () => { paused = () => { throw new Error("out"); }; try { e.hold({}, null, 1); } catch (x) { churn(); paused = churn; return x.message + " " + e.hold({ tag: "next" }, null, 8)[1]; } });
t("trap not caught", () => e.trapcatch(0));
t("trap not taken", () => e.trapcatch(1));
t("script error caught by catch_all", () => { inside = () => { throw 1; }; return e.calltrap(3); });
t("wasm trap from import not caught", () => { inside = () => e.load(-1); return e.calltrap(3); });
t("stack overflow from import", () => { const r = () => r(); inside = r; return e.calltrap(3); });
// No handler catches a stack overflow or a trap, raised in wasm or in script,
// thrown again or not; script errors it does catch.
const catching = fn => { inside = fn; return e.calltrap(3); };
const overflow = () => { const r = () => r(); try { r(); } catch (x) { return x; } };
t("overflow thrown again", () => catching(() => { throw overflow(); }));
t("own RangeError", () => catching(() => { throw new RangeError("Maximum call stack size exceeded."); }));
t("own out of memory", () => catching(() => { throw new RangeError("Out of memory"); }));
t("own RuntimeError", () => catching(() => { throw new WebAssembly.RuntimeError("Out of bounds memory access"); }));
t("string out of memory", () => catching(() => "x".repeat(2 ** 31 - 1).length + 1));
t("trap thrown again", () => { let x; try { e.load(-1); } catch (error) { x = error; } return catching(() => { throw x; }); });
t("still running", () => e.load(4));
