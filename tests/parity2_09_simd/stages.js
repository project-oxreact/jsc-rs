// One SIMD module per row, taken through each stage from JavaScript:
// validate, compile, instantiate, then the exported call. A stage that fails
// ends the row with the error it threw.
function leb(n) { const o = []; do { let b = n % 128; n = Math.floor(n / 128); o.push(n ? b | 128 : b); } while (n); return o; }
const section = (id, body) => [id, ...leb(body.length), ...body];
// An exported "f" of the given signature over one page of memory.
function build(params, results, locals, body) {
    const code = [...locals, ...body, 0x0b];
    return new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0,
        ...section(1, [1, 0x60, params.length, ...params, results.length, ...results]),
        ...section(3, [1, 0]),
        ...section(5, [1, 0, 1]),
        ...section(7, [1, 1, 102, 0, 0]),
        ...section(10, [1, ...leb(code.length), ...code])]);
}
const I32 = 0x7f, V = 0x7b;
const simd = (op, ...rest) => [0xfd, ...leb(op), ...rest];
const konst = simd(0x0c, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0);
const get0 = [0x20, 0];
function row(name, body, options) {
    options = options || {};
    const bytes = build(options.params || [I32], options.results || [I32], options.locals || [0], body);
    const stages = ["validate=" + WebAssembly.validate(bytes)];
    let stage = "compile";
    try {
        const module = new WebAssembly.Module(bytes);
        stages.push("compile=ok");
        stage = "instantiate";
        const f = new WebAssembly.Instance(module).exports.f;
        stages.push("instantiate=ok");
        stage = "call";
        stages.push("call=" + f(options.argument === undefined ? 0 : options.argument));
    } catch (e) {
        stages.push(stage + "=" + e.constructor.name + ": " + e.message.replace(/ \(evaluating.*/, ""));
    }
    print(name + " | " + stages.join(" | "));
}
// Lane operations, add, loads and stores.
row("extract_lane", [...konst, ...simd(0x1b, 3)]);
row("extract_lane index 4", [...konst, ...simd(0x1b, 4)]);
row("replace_lane", [...konst, ...get0, ...simd(0x1c, 1), ...simd(0x1b, 1)], { argument: 77 });
row("i8x16 lane index 16", [...konst, ...simd(0x15, 16)]);
row("i32x4.add", [...konst, ...konst, ...simd(0xae), ...simd(0x1b, 2)]);
row("i32x4.add one operand", [...konst, ...simd(0xae), ...simd(0x1b, 0)]);
row("shuffle index 32", [...konst, ...konst, ...simd(0x0d, 32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0), ...simd(0x1b, 0)]);
row("store then load", [0x41, 0, ...konst, ...simd(0x0b, 4, 0), ...get0, ...simd(0x00, 4, 0), ...simd(0x1b, 1)]);
row("load alignment 32", [...get0, ...simd(0x00, 5, 0), ...simd(0x1b, 0)]);
row("load past the end", [...get0, ...simd(0x00, 4, 0), ...simd(0x1b, 0)], { argument: 65521 });
row("store past the end", [...get0, ...konst, ...simd(0x0b, 4, 0), 0x41, 0], { argument: 65521 });
row("load_lane index 4", [...get0, ...konst, ...simd(0x56, 2, 0, 4), ...simd(0x1b, 0)]);
row("v128.const cut short", [...simd(0x0c, 1, 2, 3)]);
row("undefined opcode", [...simd(0x9a)]);
row("v128 local", [...konst, 0x21, 1, 0x20, 1, ...simd(0x1b, 3)], { locals: [1, 1, V] });
