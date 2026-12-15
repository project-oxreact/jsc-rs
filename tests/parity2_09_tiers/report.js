// One function of each tier outcome, run often enough to be compiled.
const x = inst({ types: [FT([I32, I32], [I32]), FT([I32], [I32])], funcs: [
    // Compiles.
    { type: 0, name: "add", body: [0x20, 0, 0x20, 1, 0x6a] },
    // One slot more than a block passes on.
    { type: 1, name: "slots", locals: [[64, I32]], body: [0x20, 0] },
    // Two dispatcher steps in a short loop.
    { type: 1, name: "steps", locals: [[1, I32]], body: [
        0x03, 0x40, 0x20, 0, 0xfd, 0x11, 0xfd, 0x1b, 0, 0x20, 1, 0x6a, 0x21, 1,
        0x20, 0, 0x41, 1, 0x6b, 0x22, 0, 0x0d, 0, 0x0b, 0x20, 1] },
    // Never called.
    { type: 1, name: "cold", body: [0x20, 0] },
    // Compiles, then traps.
    { type: 0, name: "divide", body: [0x20, 0, 0x20, 1, 0x6d] },
] });
let total = 0;
for (let i = 0; i < 100; ++i) total = (total + x.add(i, 1) + x.slots(i) + x.steps(20) + x.divide(1000, i + 1)) | 0;
print(total);
try { x.divide(1, 0); } catch (e) { print(e); }
try { x.divide(-2147483648, -1); } catch (e) { print(e); }
