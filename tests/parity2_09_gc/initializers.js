// Constant expressions that allocate, and their use from globals, tables and
// element segments.
const i32 = v => [0x41, v], end = 0x0b;
const def = {
    types: [STRUCT([[I32, 1], [I64, 1]]), ARRAY(I32, 1), ARRAY([0x63, 0], 1), FT([], [I32]), FT([I32], [I32]), STRUCT([[0x78, 1], [0x77, 1], [V128, 0]])],
    funcs: [
        { type: 3, name: "g0", body: [0x23, 0, 0xfb, 2, 0, 0] },
        { type: 3, name: "g1", body: [0x23, 1, 0xfb, 15] },
        { type: 3, name: "g1sum", body: [0x23, 1, 0x41, 2, 0xfb, 11, 1] },
        { type: 3, name: "g2", body: [0x23, 2, 0xfb, 15] },
        { type: 3, name: "g3", body: [0x23, 3, 0xfb, 15] },
        { type: 3, name: "g4", body: [0x23, 4, 0xfb, 29] },
        { type: 4, name: "tab", body: [0x20, 0, 0x25, 0, 0xfb, 23, 0, 0xfb, 2, 0, 0] },
        { type: 4, name: "arr", body: [0x23, 2, 0x20, 0, 0xfb, 11, 2, 0xfb, 2, 0, 0] },
        { type: 3, name: "packed", body: [0x23, 5, 0xfb, 3, 5, 0, 0x23, 5, 0xfb, 4, 5, 1, 0x6a] },
        { type: 3, name: "vector", body: [0x23, 5, 0xfb, 2, 5, 2, 0xfd, 0x1b, 3] },
    ],
    globals: [
        [0x64, 0, 0, ...i32(11), 0x42, 2, 0xfb, 0, 0, end],
        [0x64, 1, 0, ...i32(7), ...i32(8), ...i32(9), 0xfb, 8, 1, 3, end],
        [0x64, 2, 0, 0x23, 0, ...i32(3), 0xfb, 6, 2, end],
        [0x64, 1, 1, ...i32(4), 0xfb, 7, 1, end],
        [0x6c, 0, ...i32(20), ...i32(1), 0x6a, 0xfb, 28, end],
        [0x64, 5, 0, 0x41, 0x7f, 0x41, 0x7f, 0xfd, 0x0c, 1,0,0,0, 2,0,0,0, 3,0,0,0, 4,0,0,0, 0xfb, 0, 5, end],
    ],
    tables: [[0x40, 0, 0x63, 0, 0, 2, ...i32(5), 0x42, 1, 0xfb, 0, 0, end]],
};
const e = inst(def);
for (const n of ["g0", "g1", "g1sum", "g2", "g3", "g4", "packed", "vector"]) t(n, () => e[n]());
t("tab0", () => e.tab(0)); t("tab1", () => e.tab(1)); t("tab2", () => e.tab(2));
t("arr0", () => e.arr(0)); t("arr2", () => e.arr(2)); t("arr3", () => e.arr(3));
