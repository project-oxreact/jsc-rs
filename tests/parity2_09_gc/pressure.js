// Allocation far past the buffer budget with no forced collection: garbage,
// cycles and a few survivors, inside one call and across calls, and while a
// call is suspended in script.
const i32 = v => [0x41, ...sleb(v)];
const get = n => [0x20, n], set = n => [0x21, n], tee = n => [0x22, n];
// while (--local0 >= 0) body
const loop = body => [0x02, 0x40, 0x03, 0x40, ...get(0), 0x45, 0x0d, 1, ...get(0), ...i32(1), 0x6b, ...set(0), ...body, 0x0c, 0, 0x0b, 0x0b];
const def = {
    types: [STRUCT([[I32, 1], [[0x63, 0], 1]]), ARRAY(I32, 1), FT([I32], [I32]), FT([], []), FT([I32], [[0x63, 0]]), FT([[0x63, 0]], [I32])],
    imports: [{ name: "host", kind: 0, desc: [3] }],
    funcs: [
        // Churns 4 KiB arrays, keeping the first one live throughout.
        { type: 2, name: "arrays", locals: [[2, 0x63, 1]], body: [...i32(77), ...i32(1024), 0xfb, 6, 1, ...set(1), ...loop([...i32(1), ...i32(1024), 0xfb, 6, 1, ...set(2)]), ...get(1), ...i32(1023), 0xfb, 11, 1] },
        // Churns two-struct cycles, keeping a chain of every 1000th head.
        { type: 2, name: "cycles", locals: [[3, 0x63, 0]], body: [...loop([
            ...get(0), 0xd0, 0, 0xfb, 0, 0, ...set(1),
            ...get(0), ...get(1), 0xfb, 0, 0, ...set(2),
            ...get(1), ...get(2), 0xfb, 5, 0, 1,
            ...get(0), ...i32(1000), 0x70, 0x45, 0x04, 0x40, ...get(0), ...get(3), 0xfb, 0, 0, ...set(3), 0x0b,
        ]), ...i32(0), ...set(0), 0x02, 0x40, 0x03, 0x40, ...get(3), 0xd1, 0x0d, 1,
            ...get(0), ...get(3), 0xfb, 2, 0, 0, 0x6a, ...set(0), ...get(3), 0xfb, 2, 0, 1, ...set(3), 0x0c, 0, 0x0b, 0x0b, ...get(0)] },
        { type: 4, name: "make", body: [...get(0), 0xd0, 0, 0xfb, 0, 0] },
        { type: 5, name: "value", body: [...get(0), 0xfb, 2, 0, 0] },
        // Holds an object in a local and another on the stack across a call
        // into script, which churns.
        { type: 2, name: "suspended", locals: [[1, 0x63, 0]], body: [...get(0), 0xd0, 0, 0xfb, 0, 0, ...set(1), ...get(0), ...i32(1), 0x6a, 0xd0, 0, 0xfb, 0, 0, 0x10, 0, 0xfb, 2, 0, 0, ...get(1), 0xfb, 2, 0, 0, 0x6a] },
    ],
};
let inside = null;
const e = inst(def, { m: { host: () => inside && inside() } });
t("arrays", () => e.arrays(100000));
t("cycles", () => e.cycles(300000));
t("arrays again", () => e.arrays(100000));
let kept = [];
for (let i = 0; i < 100000; ++i) { const s = e.make(i); if (i % 10000 === 0) kept.push(s); }
t("kept from script", () => kept.map(s => e.value(s)).join());
inside = () => { e.arrays(60000); e.cycles(100000); };
t("suspended", () => e.suspended(20));
inside = () => { inside = null; e.suspended(1); e.arrays(60000); };
t("suspended twice", () => e.suspended(30));
inside = () => { e.arrays(20000); throw new Error("unwound"); };
t("unwound", () => e.suspended(40));
inside = null;
t("after unwinding", () => e.arrays(100000));
