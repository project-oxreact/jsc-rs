const e = inst({ types: [STRUCT([[I32, 1]]), ARRAY(I32, 1), FT([], [I32])], funcs: [
    { type: 2, name: "cast_struct", body: [0xd0, 0x6e, 0xfb, 22, 0, 0xd1] },
    { type: 2, name: "cast_array", body: [0xd0, 0x6e, 0xfb, 22, 1, 0xd1] },
    { type: 2, name: "cast_structref", body: [0xd0, 0x6e, 0xfb, 22, 0x6b, 0xd1] },
    { type: 2, name: "cast_wrong", body: [0xfb, 1, 0, 0xfb, 22, 1, 0xd1] },
    { type: 2, name: "test_struct", body: [0xd0, 0x6e, 0xfb, 20, 0] },
    { type: 2, name: "eq_null", body: [0xd0, 0x71, 0xd0, 0x6d, 0xd3] },
] });
for (const n of ["cast_struct", "cast_array", "cast_structref", "cast_wrong", "test_struct", "eq_null"]) t(n, () => e[n]());
