// `memory.atomic.wait` and `notify` against the script's own Atomics on the
// same shared memory.
const def = {
    types: [FT([I32, I32], [I32]), FT([I32, I32, I64], [I32]), FT([I32, I64, I64], [I32])],
    imports: [{ name: "mem", kind: 2, desc: [3, 1, 4] }],
    funcs: [
        { type: 0, name: "notify", body: [0x20, 0, 0x20, 1, 0xfe, 0x00, 2, 0] },
        { type: 1, name: "wait32", body: [0x20, 0, 0x20, 1, 0x20, 2, 0xfe, 0x01, 2, 0] },
        { type: 2, name: "wait64", body: [0x20, 0, 0x20, 1, 0x20, 2, 0xfe, 0x02, 3, 0] },
    ],
};
const memory = new WebAssembly.Memory({ initial: 1, maximum: 4, shared: true });
const e = inst(def, { m: { mem: memory } });
const view = new Int32Array(memory.buffer);
// Each is woken by a wasm notify, or by the script's own.
for (const [i, slot] of [[0, 0], [1, 0], [2, 0], [3, 1]].entries())
    Atomics.waitAsync(view, slot[1], 0).value.then(r => print("woken " + i + ": " + r));
t("notify none", () => e.notify(8, 10));
t("notify one", () => e.notify(0, 1));
t("notify two", () => e.notify(0, 2));
t("notify rest", () => e.notify(0, -1));
t("notify again", () => e.notify(0, -1));
t("script notify", () => Atomics.notify(view, 1, 1));
t("wait32 mismatch", () => e.wait32(0, 5, -1n));
t("wait32 zero", () => e.wait32(0, 0, 0n));
t("wait32 short", () => e.wait32(0, 0, 1000000n));
t("wait64 mismatch", () => e.wait64(8, 1n, -1n));
t("wait64 short", () => e.wait64(8, 0n, 1000000n));
t("wait misaligned", () => e.wait32(2, 0, 0n));
t("wait out of bounds", () => e.wait32(65536, 0, 0n));
memory.grow(1);
t("wait after growth", () => e.wait32(65536, 0, 0n));
t("old view", () => view.length);
t("new view", () => new Int32Array(memory.buffer).length);
