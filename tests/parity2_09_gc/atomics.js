// atomics
for (const [shared, name] of [[[0, 1], "unshared"], [[3, 1, 2], "shared"]]) {
    const e = inst({ types: [FT([I32], [I32]), FT([I32, I32, I64], [I32]), FT([I32, I32], [I32]), FT([I32, I64, I64], [I32]), FT([I32, I32], []), FT([I32, I32, I32], [I32])], memory: [shared], funcs: [
        { type: 0, name: "load", body: [0x20, 0, 0xfe, 0x10, 2, 0] },
        { type: 0, name: "load16", body: [0x20, 0, 0xfe, 0x13, 1, 0] },
        { type: 4, name: "store", body: [0x20, 0, 0x20, 1, 0xfe, 0x17, 2, 0] },
        { type: 2, name: "add8", body: [0x20, 0, 0x20, 1, 0xfe, 0x20, 0, 0] },
        { type: 2, name: "xchg", body: [0x20, 0, 0x20, 1, 0xfe, 0x41, 2, 0] },
        { type: 5, name: "cas", body: [0x20, 0, 0x20, 1, 0x20, 2, 0xfe, 0x48, 2, 0] },
        { type: 5, name: "cas8", body: [0x20, 0, 0x20, 1, 0x20, 2, 0xfe, 0x4a, 0, 0] },
        { type: 2, name: "notify", body: [0x20, 0, 0x20, 1, 0xfe, 0x00, 2, 0] },
        { type: 1, name: "wait32", body: [0x20, 0, 0x20, 1, 0x20, 2, 0xfe, 0x01, 2, 0] },
        { type: 3, name: "wait64", body: [0x20, 0, 0x20, 1, 0x20, 2, 0xfe, 0x02, 3, 0] },
    ] });
    for (const a of [0, 1, 2, 65532, 65533, 65535, 65536, -1]) { t(name + " load " + a, () => e.load(a)); t(name + " load16 " + a, () => e.load16(a)); }
    t(name + " store 1", () => e.store(1, 2)); t(name + " store 65537", () => e.store(65537, 2));
    t(name + " add8", () => e.add8(7, 300)); t(name + " add8b", () => e.add8(7, 300)); t(name + " xchg", () => e.xchg(8, 5)); t(name + " cas ok", () => e.cas(8, 5, 9)); t(name + " cas no", () => e.cas(8, 5, 11)); t(name + " load8", () => e.load(8));
    t(name + " cas8 wrap", () => e.cas8(9, 0x100, 0x1ff)); t(name + " load8", () => e.load(8));
    for (const a of [0, 1, 65536]) { t(name + " notify " + a, () => e.notify(a, -1)); t(name + " wait32 ne " + a, () => e.wait32(a, 77, 0n)); }
    t(name + " wait32 timeout", () => e.wait32(16, 0, 0n)); t(name + " wait32 short", () => e.wait32(16, 0, 1000000n));
    t(name + " wait64 ne", () => e.wait64(16, 3n, -1n)); t(name + " wait64 to", () => e.wait64(16, 0n, 0n)); t(name + " wait64 unaligned", () => e.wait64(4, 0n, 0n));
}
