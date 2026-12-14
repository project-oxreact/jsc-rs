const e = inst({ types: [FT([], [I32]), FT([], [I32]), FT([0x70], [I32])], funcs: [
    { type: 0, name: "f", body: [0x41, 1] },
    { type: 2, name: "cast_null", body: [0xd0, 0x70, 0xfb, 22, 0, 0xd1] },
    { type: 2, name: "cast_arg", body: [0x20, 0, 0xfb, 22, 0, 0xd1] },
    { type: 2, name: "cast_null_abs", body: [0xd0, 0x70, 0xfb, 22, 0x70, 0xd1] },
    { type: 2, name: "test_null", body: [0xd0, 0x70, 0xfb, 20, 0] },
    { type: 2, name: "testn_null", body: [0xd0, 0x70, 0xfb, 21, 0] },
    { type: 2, name: "cast_extern", body: [0xd0, 0x6f, 0xfb, 22, 0x6f, 0xd1] },
    { type: 2, name: "asnn_extern", body: [0xd0, 0x6f, 0xd4, 0xd1] },
] });
for (const n of ["cast_null", "cast_null_abs", "test_null", "testn_null", "cast_extern", "asnn_extern"]) t(n, () => e[n](null));
t("cast_arg null", () => e.cast_arg(null)); t("cast_arg f", () => e.cast_arg(e.f));
