// One feature per `//==` chunk. The test runs the text above the first marker
// with one chunk, each in a shell of its own, because a refusal ends a script.
// A chunk prints one line per stage it reaches.
function leb(n) { const o = []; do { let b = n % 128; n = Math.floor(n / 128); o.push(n ? b | 128 : b); } while (n); return o; }
const sec = (id, body) => [id, ...leb(body.length), ...body];
const I32 = 0x7f, I64 = 0x7e;
// Sections of a module exporting "f" [] -> [i32]. `extra` adds sections by id.
function build(body, o) {
    o = o || {};
    const code = [...(o.locals || [0]), ...body, 0x0b];
    const types = [o.sig || [0x60, 0, 1, I32], ...(o.types || [])];
    const out = [0, 97, 115, 109, 1, 0, 0, 0,
        ...sec(1, [types.length, ...types.flat()]),
        ...sec(3, [1 + (o.more || []).length, 0, ...(o.more || []).map(m => m[0])])];
    if (o.table) out.push(...sec(4, o.table));
    if (o.memory) out.push(...sec(5, o.memory));
    if (o.tag) out.push(...sec(13, o.tag));
    if (o.global) out.push(...sec(6, o.global));
    out.push(...sec(7, [1, 1, 102, 0, 0]));
    if (o.element) out.push(...sec(9, o.element));
    if (o.datacount) out.push(...sec(12, o.datacount));
    const bodies = [code, ...(o.more || []).map(m => m[1])];
    out.push(...sec(10, [bodies.length, ...bodies.map(b => [...leb(b.length), ...b]).flat()]));
    if (o.data) out.push(...sec(11, o.data));
    return new Uint8Array(out);
}
const clean = e => e.constructor.name + ": " + e.message.replace(/ \(evaluating.*/, "");
function row(body, o) {
    let stage = "validate";
    try {
        const bytes = build(body, o);
        print("validate=" + WebAssembly.validate(bytes));
        stage = "compile";
        const module = new WebAssembly.Module(bytes);
        print("compile=ok");
        stage = "instantiate";
        const f = new WebAssembly.Instance(module).exports.f;
        print("instantiate=ok");
        stage = "call";
        print("call=" + f(...(o && o.args || [])));
    } catch (e) { print(stage + "=" + clean(e)); }
}
//== sign extension
row([0x41,0xff,0x01, 0xc0]);
//== saturating truncation
row([0x43,0,0,0x80,0x7f, 0xfc,0]);
//== multi-value
row([0x02,1, 0x41,2, 0x41,3, 0x0b, 0x6a], { types: [[0x60,0,2,I32,I32]] });
//== bulk memory
row([0x41,0, 0x41,7, 0x41,4, 0xfc,11,0, 0x41,0, 0x28,2,0], { memory: [1,0,1] });
//== reference types
row([0xd0,0x70, 0xd1]);
//== typed function references
row([0xd2,1, 0x14,1, 0x41,8], { types: [[0x60,0,0]], element: [1,3,0,1,1], more: [[1,[0,0x0b]]] });
//== call_ref of the wrong type
row([0xd2,0, 0x14,1, 0x41,8], { types: [[0x60,0,0]], element: [1,3,0,1,0] });
//== call_ref with a result
row([0xd2,1, 0x14,0], { element: [1,3,0,1,1], more: [[0,[0,0x41,9,0x0b]]] });
//== tail call
row([0x12,1], { more: [[0,[0,0x41,5,0x0b]]] });
//== exceptions, try_table
row([0x02,0x40, 0x1f,0x40,1,0x02,0, 0x08,0, 0x0b, 0x0b, 0x41,4], { types: [[0x60,0,0]], tag: [1,0,1] });
//== exceptions, legacy try
row([0x06,I32, 0x08,0, 0x19, 0x41,6, 0x0b], { types: [[0x60,0,0]], tag: [1,0,1] });
//== relaxed simd
row([0xfd,0x0c,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0, 0xfd,0x0c,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0, 0xfd,0x80,2, 0xfd,0x1b,0]);
//== atomic fence
row([0xfe,3,0, 0x41,1]);
//== atomic load
row([0x41,0, 0xfe,0x10,2,0], { memory: [1,0,1] });
//== shared memory add
row([0x41,0, 0x41,5, 0xfe,0x1e,2,0, 0x1a, 0x41,0, 0x28,2,0], { memory: [1,3,1,1] });
//== gc i31
row([0x41,7, 0xfb,0x1c, 0xfb,0x1d]);
//== gc ref.eq
row([0xd0,0x6d, 0xd0,0x6d, 0xd3]);
//== gc struct
row([0xfb,1,1, 0x1a, 0x41,3], { types: [[0x5f,1,I32,1]] });
//== gc array
row([0x41,2, 0xfb,7,1, 0xfb,0x0f], { types: [[0x5e,I32,1]] });
//== memory64
row([0x42,0, 0x28,2,0], { memory: [1,4,1] });
//== table64
row([0x41,1], { table: [1,0x70,4,1] });
//== multi-memory
row([0x41,0, 0x28,0x42,1,0], { memory: [2,0,1,0,1] });
//== wide arithmetic
row([0x42,1, 0x42,0, 0x42,2, 0x42,0, 0xfc,0x13, 0x1a, 0xa7]);
//== extended const
row([0x23,0], { global: [1,I32,0, 0x41,2, 0x41,3, 0x6a, 0x0b] });
//== custom page size
row([0x41,1], { memory: [1,8,1,0] });
//== self-referential function type
row([0x41,1], { types: [[0x60,1,0x63,1,0]] });
//== nullable typed reference global
row([0x41,1], { types: [[0x60,0,0]], global: [1,0x63,1,0, 0xd0,1, 0x0b] });
//== undefined 0xfc opcode
row([0xfc,0x7f]);
//== undefined atomic opcode
row([0xfe,0x7f]);
//== undefined gc opcode
row([0xfb,0x7f]);
//== i64 in and out
row([0x20,0], { sig: [0x60,1,I64,1,I64], args: [-5n] });
//== f32 and f64
row([0x20,0, 0xbb, 0x20,1, 0xa0], { sig: [0x60,2,0x7d,0x7c,1,0x7c], args: [0.1, 0.2] });
//== externref in and out
row([0x20,0], { sig: [0x60,1,0x6f,1,0x6f], args: ["kept"] });
//== funcref out
row([0xd2,0], { sig: [0x60,0,1,0x70], element: [1,3,0,1,0] });
//== v128 parameter
row([0x20,0, 0xfd,0x1b,0], { sig: [0x60,1,0x7b,1,I32], args: [1] });
//== v128 result
row([0xfd,0x0c,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0], { sig: [0x60,0,1,0x7b] });
//== v128 exported global
try {
    var bytes = [0,97,115,109,1,0,0,0, ...sec(6, [1,0x7b,0, 0xfd,0x0c,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0, 0x0b]), ...sec(7, [1,1,103,3,0])];
    var g = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array(bytes))).exports.g;
    print("instantiate=ok");
    print("value=" + g.value);
} catch (e) { print(clean(e)); }
//== Tag and Exception
try { print((function () { var t = new WebAssembly.Tag({ parameters: ["i32"] }); return new WebAssembly.Exception(t, [3]).getArg(t, 0); })()); } catch (e) { print(clean(e)); }
//== JSTag
try { print(typeof WebAssembly.JSTag); } catch (e) { print(clean(e)); }
//== v128 Global constructor
try { print(typeof new WebAssembly.Global({ value: "v128" })); } catch (e) { print(clean(e)); }
//== shared Memory descriptor
try { print(new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true }).buffer.constructor.name); } catch (e) { print(clean(e)); }
//== Memory64 descriptor
try { print(typeof new WebAssembly.Memory({ initial: 1n, address: "i64" })); } catch (e) { print(clean(e)); }
//== promise integration
try { print(typeof WebAssembly.Suspending + " " + typeof WebAssembly.promising); } catch (e) { print(clean(e)); }
//== streaming
try { print(typeof WebAssembly.compileStreaming + " " + typeof WebAssembly.instantiateStreaming); } catch (e) { print(clean(e)); }
//== twelve memories without a maximum
var module = new WebAssembly.Module(build([0x41,1], { memory: [1,0,1] }));
for (var i = 0; i < 12; ++i) new WebAssembly.Instance(module);
print("twelve instances");
//== a closure over each export, twelve times
var module = new WebAssembly.Module(build([0x41,1], { memory: [1,0,1] }));
function read() { const f = new WebAssembly.Instance(module).exports.f; return [0].map(() => f())[0]; }
var sum = 0;
for (var i = 0; i < 12; ++i) sum += read();
print(sum);
//== two hundred closures, none kept
var module = new WebAssembly.Module(build([0x41,1], { memory: [1,0,1] }));
function read() { const f = new WebAssembly.Instance(module).exports.f; return [0].map(() => f())[0]; }
function bytes() { const b = new ArrayBuffer(1 << 22); return [0].map(() => b.byteLength)[0]; }
var sum = 0;
for (var i = 0; i < 200; ++i) { sum += read(); sum += bytes(); }
print(sum);
//== kept closures survive the pressure of dropped ones
var module = new WebAssembly.Module(build([0x20,0, 0x28,2,0], { memory: [1,0,1], sig: [0x60,1,I32,1,I32] }));
var kept = [];
function make(i) {
    const e = new WebAssembly.Instance(module).exports;
    const view = new Int32Array(1 << 16);
    view[7] = i;
    return () => view[7] + e.f(0);
}
for (var i = 0; i < 64; ++i) { const f = make(i); if (i % 16 == 3) kept.push(f); }
print(kept.map(f => f()).join());
