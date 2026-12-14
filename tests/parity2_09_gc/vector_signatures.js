const V = 0x7b;
const c = (a) => [0xfd, 0x0c, a,0,0,0, 0,0,0,0, 0,0,0,0, 0,0,0,0];
const lane = [0xfd, 0x1b, 0];
const e = inst({ types: [
    FT([V, I32, V], [V, I32]),      // 0
    FT([], [I32]),                  // 1
    FT([V], [V]),                   // 2
    FT([V], []),                    // 3 tag
    FT([I32, V], [I32, V]),         // 4 block
  ], tags: [[0, 3]], funcs: [
    { type: 0, name: "mix", body: [0x20, 2, 0x20, 0, 0xfd, 0xae, 0x01, 0x20, 1] },
    { type: 1, name: "call", body: [...c(5), 0x41, 7, ...c(9), 0x10, 0, 0x1a, ...lane] },
    { type: 1, name: "dropv", body: [0x41, 3, ...c(5), 0x41, 7, ...c(9), 0x10, 0, 0x1a, 0x1a] },
    { type: 2, name: "id", body: [0x20, 0] },
    { type: 1, name: "drop_id", body: [0x41, 11, ...c(1), 0x10, 3, 0x1a] },
    { type: 1, name: "locals", locals: [[1, V], [1, I32]], body: [...c(8), 0x41, 6, ...c(2), 0x10, 0, 0x21, 1, 0x21, 0, 0x20, 0, ...lane, 0x20, 1, 0x6a] },
    { type: 1, name: "block", body: [0x41, 4, ...c(6), 0x02, 4, 0x0b, 0x1a] },
    { type: 1, name: "loop", body: [0x41, 4, ...c(6), 0x03, 4, 0x0b, 0x1a] },
    { type: 1, name: "ifelse", body: [0x41, 4, ...c(6), 0x41, 0, 0x04, 4, 0x1a, ...c(1), 0x05, 0x1a, ...c(2), 0x0b, 0x1a] },
    { type: 1, name: "br", body: [0x41, 4, ...c(6), 0x02, 4, 0x0c, 0, 0x0b, 0x1a] },
    { type: 1, name: "throwc", body: [0x41, 13, 0x06, 0x40, ...c(3), 0x08, 0, 0x07, 0, 0x1a, 0x0b] },
    { type: 1, name: "select", body: [...c(3), 0x41, 1, ...c(4), 0x10, 0, 0x1a, ...c(5), 0x41, 1, 0x1b, ...lane] },
    { type: 1, name: "indirect", body: [0x41, 3, ...c(5), 0x41, 0, 0x11, 2, 0, 0x1a] },
    { type: 1, name: "callref", body: [0x41, 9, ...c(5), 0xd2, 3, 0x14, 2, 0x1a] },
  ], tables: [[0x70, 0, 1]], elements: [[0, 0x41, 0, 0x0b, 1, 3]] });
for (const n of ["call","dropv","drop_id","locals","block","loop","ifelse","br","throwc","select","indirect","callref"]) t(n, () => e[n]());
t("mix", () => e.mix(1, 2, 3)); t("id", () => e.id(1));
t("import", () => inst({ types: [FT([V], []), FT([], [])], imports: [{ name: "f", kind: 0, desc: [0] }], funcs: [{ type: 1, name: "go", body: [...c(1), 0x10, 0] }] }, { m: { f: () => print("called") } }).go());
t("import_result", () => inst({ types: [FT([], [V]), FT([], [])], imports: [{ name: "f", kind: 0, desc: [0] }], funcs: [{ type: 1, name: "go", body: [0x10, 0, 0x1a] }] }, { m: { f: () => { print("called"); return 1; } } }).go());
t("import_wasm", () => inst({ types: [FT([V], [V]), FT([], [I32])], imports: [{ name: "f", kind: 0, desc: [0] }], funcs: [{ type: 1, name: "go", body: [...c(21), 0x10, 0, ...lane] }] }, { m: { f: e.id } }).go());
