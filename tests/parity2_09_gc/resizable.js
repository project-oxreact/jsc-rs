// The resizable view of a memory that is not shared: it follows the memory,
// grows it by whole pages, and is detached by switching back.
const def = {
    types: [FT([I32], [I32]), FT([I32, I32], [])],
    memory: [[1, 1, 5]],
    exports: [[1, 109, 2, 0]],
    funcs: [
        { type: 0, name: "grow", body: [0x20, 0, 0x40, 0] },
        { type: 0, name: "load", body: [0x20, 0, 0x2d, 0, 0] },
        { type: 1, name: "store", body: [0x20, 0, 0x20, 1, 0x3a, 0, 0] },
    ],
};
const e = inst(def), m = e.m;
const fixed = m.buffer, before = new Uint8Array(fixed);
before[1] = 9;
let r, tracking, ranged, data;
t("switch", () => { r = m.toResizableBuffer(); return String([fixed.detached, before.length, r.resizable, r.byteLength, r.maxByteLength, m.buffer === r, m.toResizableBuffer() === r]); });
t("views", () => { tracking = new Uint8Array(r); ranged = new Uint8Array(r, 65530, 6); return "made"; });
t("out of range view", () => ranged.length);
t("data", () => { data = new DataView(r); return data.byteLength + " " + tracking[1]; });
t("through", () => { e.store(2, 5); tracking[3] = 6; return tracking[2] + " " + e.load(3); });
t("instruction grow", () => e.grow(1) + " " + String([r.byteLength, tracking.length, ranged.length, data.byteLength, r.detached, m.buffer === r, tracking[1]]));
t("method grow", () => m.grow(1) + " " + [r.byteLength, tracking.length]);
t("new pages", () => { tracking[196607] = 4; return e.load(196607); });
t("grow zero", () => m.grow(0) + " " + [r.byteLength, r.detached]);
t("resize same", () => { r.resize(196608); return r.byteLength; });
t("resize up", () => { r.resize(262144); return String([r.byteLength, tracking.length, e.grow(0), tracking[196607]]); });
t("resize partial page", () => r.resize(262145));
t("resize down", () => r.resize(65536));
t("resize past maximum", () => r.resize(393216));
t("resize negative", () => r.resize(-1));
t("after failed resizes", () => r.byteLength);
t("transfer", () => r.transfer());
t("transfer length", () => r.transfer(10));
t("transferToFixedLength", () => r.transferToFixedLength());
t("slice", () => r.slice(1, 4).resizable + " " + new Uint8Array(r.slice(1, 4)).join());
t("Atomics", () => { const a = new Int32Array(r); Atomics.store(a, 0, 7); return Atomics.load(a, 0) + " " + a.length; });
t("iteration with growth", () => { let n = 0; for (const x of new Uint8Array(r, 0)) { if (n === 0) m.grow(1); ++n; } return n; });
t("grow to maximum", () => e.grow(0) + " " + r.byteLength + " " + e.grow(1) + " " + r.byteLength);
t("fixed", () => { const f = m.toFixedLengthBuffer(); return String([r.detached, r.resizable, r.byteLength, r.maxByteLength, tracking.length, f.resizable, f.byteLength, m.buffer === f]); });
t("resize detached", () => r.resize(65536));
t("again", () => { const s = m.toResizableBuffer(); return String([s === r, s.byteLength, new Uint8Array(s)[196607]]); });
t("exported twice", () => inst({ types: def.types, imports: [{ name: "mem", kind: 2, desc: [1, 1, 5] }], exports: [[1, 109, 2, 0]] }, { m: { mem: m } }).m.buffer === m.buffer);
const unbounded = new WebAssembly.Memory({ initial: 1 });
t("no maximum", () => unbounded.toResizableBuffer());
const own = new WebAssembly.Memory({ initial: 0, maximum: 2 });
t("constructed", () => { const s = own.toResizableBuffer(); own.grow(1); s.resize(131072); return String([s.byteLength, s.maxByteLength]); });
