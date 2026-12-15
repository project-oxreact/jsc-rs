// Hot functions behind more cold ones than any fixed buffer of rows held, in
// two instances of one run, and a third instance whose one function compiles
// to a block too large for machine code.
const cold = Array.from({ length: 4096 }, () => ({ type: 0, body: [0x20, 0] }));
const large = new WebAssembly.Module(module({ types: [FT([I32], [I32])], funcs: cold.concat(
    // One slot more than a block passes on.
    { type: 0, name: "fallback", locals: [[64, I32]], body: [0x20, 0] },
    { type: 0, name: "native", body: [0x20, 0] }) }));
let total = 0;
for (let n = 0; n < 2; ++n) {
    const x = new WebAssembly.Instance(large).exports;
    for (let i = 0; i < 200; ++i) total = (total + x.fallback(i) + x.native(i)) | 0;
}
const adds = Array.from({ length: 600 }, () => [0x20, 0, 0x6a]).flat();
const y = inst({ types: [FT([I32], [I32])], funcs: [{ type: 0, name: "long", body: [0x20, 0, ...adds] }] });
for (let i = 0; i < 200; ++i) total = (total + y.long(i)) | 0;
print(total);
