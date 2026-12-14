// What SIMD disabled rejects, against bytes that are malformed either way. The
// golden file is `--useWasmSIMD=false`; `malformed.golden` is the same script
// with SIMD enabled.
function leb(n) { const o = []; do { let b = n % 128; n = Math.floor(n / 128); o.push(n ? b | 128 : b); } while (n); return o; }
const section = (id, body) => [id, ...leb(body.length), ...body];
const I32 = 0x7f, V = 0x7b;
const header = [0, 97, 115, 109, 1, 0, 0, 0];
function module(params, results, locals, body, extra) {
    const code = [...locals, ...body, 0x0b];
    return new Uint8Array([...header,
        ...section(1, [1, 0x60, params.length, ...params, results.length, ...results]),
        ...section(3, [1, 0]), ...section(5, [1, 0, 1]), ...(extra || []),
        ...section(10, [1, ...leb(code.length), ...code])]);
}
const body = (instructions, locals) => module([], [], locals || [0], instructions);
const simd = op => [0xfd, ...leb(op)];
const zero = [...simd(0x0c), 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
function row(name, bytes) {
    let outcome = "ok";
    try { new WebAssembly.Module(bytes); } catch (e) { outcome = e.constructor.name + ": " + e.message.replace(/ \(evaluating.*/, ""); }
    print(name + " | " + WebAssembly.validate(bytes) + " | " + outcome);
}
// Places SIMD can appear.
row("vector instruction", body([...zero, 0x1a]));
row("vector instruction after unreachable", body([0x00, ...zero, 0x1a]));
row("lane index too large", body([...zero, ...simd(0x1b), 4, 0x1a]));
row("unknown vector opcode", body(simd(0x9a)));
row("v128 local", body([], [1, 1, V]));
row("v128 block type", body([0x02, V, 0x00, 0x0b, 0x1a]));
row("v128 select annotation", body([0x00, 0x1c, 1, V, 0x1a]));
// Malformed or invalid without any vector: the same either way.
row("bad magic", new Uint8Array([0, 97, 115, 110, 1, 0, 0, 0]));
row("truncated section", new Uint8Array([...header, 1, 9, 1]));
row("unknown value type", module([0x40], [], [0], []));
row("unknown local type", body([], [1, 1, 0x40]));
row("unknown opcode", body([0x27]));
row("type error", body([0x42, 0, 0x45, 0x1a]));
row("empty module", new Uint8Array(header));
// Types this engine refuses while SIMD is enabled; they end its script.
row("v128 parameter", module([V], [], [0], []));
row("v128 result", module([], [V], [0], [0x00]));
row("v128 global", new Uint8Array([...header, ...section(6, [1, V, 0, ...zero, 0x0b])]));
// Constant expressions. These are whole sections, not function bodies.
function section_row(name, sections) {
    var m = new Uint8Array([0,97,115,109,1,0,0,0].concat(sections));
    var out;
    try { new WebAssembly.Module(m); out = "compiles"; } catch (e) { out = e.constructor.name + ": " + e.message.replace(/ \(evaluating.*$/, ""); }
    print(name + " | " + WebAssembly.validate(m) + " | " + out);
}
function sec(id, b) { return [id, b.length].concat(b); }
var sixteen = [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0];
section_row("v128.const initializes i32", sec(6, [1, 0x7f, 0, 0xfd, 0x0c].concat(sixteen, [0x0b])));
section_row("v128.const as a data offset", sec(5, [1,0,1]).concat(sec(11, [1, 0, 0xfd, 0x0c].concat(sixteen, [0x0b, 0]))));
section_row("v128.const initializes v128", sec(6, [1, 0x7b, 0, 0xfd, 0x0c].concat(sixteen, [0x0b])));
section_row("another vector opcode in an initializer", sec(6, [1, 0x7f, 0, 0xfd, 0x0f, 0x0b]));
