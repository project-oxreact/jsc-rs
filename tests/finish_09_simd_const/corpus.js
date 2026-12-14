// `v128.const`, `drop` and `select` of vectors through the WebAssembly interface. Every module
// is built from sections, and every line prints what the pinned native shell prints.
// tests/finish_09_simd_const.rs compares this engine with corpus.golden, recorded there.
function leb(n) { var o = []; do { var b = n & 127; n >>>= 7; if (n) b |= 128; o.push(b) } while (n); return o }
function sec(id, items) {
    var p = leb(items.length);
    for (var i = 0; i < items.length; i++) p = p.concat(items[i]);
    return [id].concat(leb(p.length), p);
}
// A module of functions `{type, code, locals}`, exporting each under its `name` when it has one.
function mod(types, funcs, extra) {
    extra = extra || {};
    var m = [0, 97, 115, 109, 1, 0, 0, 0].concat(sec(1, types));
    if (extra.imports) m = m.concat(sec(2, extra.imports));
    m = m.concat(sec(3, funcs.map(f => [f.type])));
    if (extra.memory) m = m.concat(sec(5, [extra.memory]));
    if (extra.tags) m = m.concat(sec(13, extra.tags));
    var first = extra.imports ? extra.imports.length : 0, exports = [];
    funcs.forEach((f, i) => { if (f.name) exports.push([1, f.name.charCodeAt(0), 0, first + i]) });
    m = m.concat(sec(7, exports));
    m = m.concat(sec(10, funcs.map(f => {
        var code = (f.locals || [0]).concat(f.code);
        return leb(code.length).concat(code);
    })));
    return new Uint8Array(m);
}
// One exported function `f`.
function one(code, type, locals) { return mod([type || [0x60, 0, 0]], [{ name: 'f', type: 0, code: code, locals: locals }]) }

var zeros = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
var count = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
var ones = [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255];
var Z = [0xfd, 0x0c].concat(zeros), K = [0xfd, 0x0c].concat(count), F = [0xfd, 0x0c].concat(ones);
var DROP = 0x1a, END = 0x0b, I32 = [0x60, 0, 1, 0x7f];

var cases = [
    ['const drop', one([].concat(Z, [DROP, END]))],
    ['two constants', one([].concat(K, [DROP], F, [DROP, END]))],
    ['scalar below', one([0x41, 42].concat(K, [DROP, END]), I32)],
    ['scalar above', one([].concat(K, [0x41, 42, 0x21, 0, DROP, 0x20, 0, END]), I32, [1, 1, 0x7f])],
    ['overlong sub-opcode', one([0xfd, 0x8c, 0x00].concat(count, [DROP, END]))],
    ['select', one([0x41, 11].concat(Z, K, [0x41, 1, 0x1b, DROP, END]), I32)],
    ['select false', one([0x41, 12].concat(Z, K, [0x41, 0, 0x1b, DROP, END]), I32)],
    ['typed select', one([0x41, 13].concat(Z, K, [0x41, 1, 0x1c, 1, 0x7b, DROP, END]), I32)],
    ['select of selects', one([0x41, 14].concat(Z, K, [0x41, 1, 0x1b], F, [0x41, 0, 0x1b, DROP, END]), I32)],
    ['select of scalars above', one([].concat(K, [0x41, 5, 0x41, 6, 0x41, 0, 0x1b, 0x21, 0, DROP, 0x20, 0, END]), I32, [1, 1, 0x7f])],
    // Code after each of these reuses the slots a vector had.
    ['slot reused after a branch', one([0x41, 30, 0x02, 0x40].concat(K, [0x0c, 0, END, 0x41, 31, 0x41, 32, DROP, DROP, END]), I32)],
    ['slot reused in else', one([0x41, 32, 0x41, 0, 0x04, 0x40].concat(K, [DROP, 0x05, 0x41, 33, 0x41, 34, DROP, DROP, END, END]), I32)],
    ['slot reused after a then branch', one([0x41, 34, 0x41, 0, 0x04, 0x40].concat(K, [0x0c, 0, 0x05, 0x41, 35, 0x41, 36, DROP, DROP, END, END]), I32)],
    ['conditional branch past a vector', one([0x02, 0x7f].concat(K, [0x41, 36, 0x41, 1, 0x0d, 0, DROP, DROP, 0x41, 37, END, END]), I32)],
    ['table branch past a vector', one([0x02, 0x7f].concat(K, [0x41, 38, 0x41, 0, 0x0e, 1, 0, 0, END, END]), I32)],
    ['select mixed', one([].concat(Z, [0x41, 1, 0x41, 1, 0x1b, DROP, END]))],
    ['branch in block', one([0x02, 0x40].concat(K, [DROP, 0x0c, 0, END, END]))],
    ['branch over vector', one([0x02, 0x7f].concat(K, [0x41, 7, 0x0c, 0, END, END]), I32)],
    ['branch below vector', one([].concat(K, [0x02, 0x7f, 0x41, 8, 0x0c, 0, END, 0x21, 0, DROP, 0x20, 0, END]), I32, [1, 1, 0x7f])],
    ['return over vector', one([].concat(K, [0x41, 9, 0x0f, END]), I32)],
    ['block with parameters', mod([I32, [0x60, 1, 0x7f, 1, 0x7f]], [{ name: 'f', type: 0, code: [].concat(K, [0x41, 20, 0x02, 1], K, [DROP, 0x41, 1, 0x6a, END, 0x21, 0, DROP, 0x20, 0, END]), locals: [1, 1, 0x7f] }])],
    ['if arms', one([0x41, 1, 0x04, 0x7f].concat(K, [DROP, 0x41, 3, 0x05], Z, [0x41, 4, 0x0c, 0, END, END]), I32)],
    ['loop', one([0x03, 0x40].concat(K, [DROP, 0x20, 0, 0x41, 1, 0x6a, 0x22, 0, 0x41, 0xe8, 7, 0x48, 0x0d, 0, END, 0x20, 0, END]), I32, [1, 1, 0x7f])],
    ['dead code', one([0x0f].concat(K, [DROP, F[0], F[1]], ones, [0x1b, END]))],
    ['unreachable', one([0x00].concat(K, [DROP, END]))],
    ['trap after constant', one([].concat(K, [DROP, 0x00, END]))],
    ['truncated immediate', one([0xfd, 0x0c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])],
    ['truncated immediate in dead code', one([0x00, 0xfd, 0x0c, 0, 0, 0, 0, END])],
    ['truncated prefix', one([0xfd])],
    ['truncated sub-opcode', one([0xfd, 0x8c])],
    ['unknown sub-opcode', one([0xfd, 0x9a, 0x01, END])],
    ['unknown sub-opcode in dead code', one([0x00, 0xfd, 0x9a, 0x01, END])],
    ['huge sub-opcode', one([0xfd, 0xff, 0xff, 0x03, END])],
    ['value left over', one([].concat(Z, [END]))],
    ['vector added', one([].concat(Z, [0x41, 1, 0x6a, DROP, END]))],
    ['vector tested', one([].concat(Z, [0x45, DROP, END]))],
    ['vector to local', one([].concat(Z, [0x21, 0, END]), 0, [1, 1, 0x7f])],
    ['vector as result', one([].concat(Z, [END]), I32)],
    ['vector as condition', one([].concat(Z, [0x04, 0x40, END, END]))],
    ['drop too many', one([].concat(Z, [DROP, DROP, END]))],
];

function thrown(e) { return e.constructor.name + ': ' + e.message.split(' (evaluating')[0] }
cases.forEach(c => {
    var name = c[0], bytes = c[1], line = name + ' |', module, instance;
    try { line += ' validate ' + WebAssembly.validate(bytes) } catch (e) { line += ' validate ' + thrown(e) }
    try { module = new WebAssembly.Module(bytes); line += ' | compile ok' } catch (e) { line += ' | compile ' + thrown(e) }
    if (module) {
        try { instance = new WebAssembly.Instance(module); line += ' | instantiate ok' } catch (e) { line += ' | instantiate ' + thrown(e) }
        if (instance) {
            try { line += ' | call ' + instance.exports.f() } catch (e) { line += ' | call ' + thrown(e) }
        }
    }
    print(line);
});

// A vector stays on the stack while the host runs, throws, reenters and grows memory.
// env.h is type () -> i32. The tag carries an i32.
var HOST = mod(
    [I32, [0x60, 1, 0x7f, 0]],
    [
        // k + h() below a live vector.
        { name: 'f', type: 0, code: [0x41, 40].concat(K, [0x10, 0, 0x21, 0, DROP, 0x20, 0, 0x6a, END]), locals: [1, 1, 0x7f] },
        // A handler below a vector catches whatever h() throws with another vector above it.
        { name: 'c', type: 0, code: [0x41, 50].concat(K, [0x06, 0x7f], F, [0x10, 0, 0x21, 0, DROP, 0x20, 0, 0x19, 0x41, 7, END, 0x21, 0, DROP, 0x20, 0, 0x6a, END]), locals: [1, 1, 0x7f] },
        // A tagged throw from under a vector, caught by its payload.
        { name: 't', type: 0, code: [0x41, 60].concat(K, [0x06, 0x7f], F, [0x41, 5, 0x08, 0, 0x07, 0, END, 0x21, 0, DROP, 0x20, 0, 0x6a, END]), locals: [1, 1, 0x7f] },
        // The catch arm reuses the slots of the vector the try body left.
        { name: 's', type: 0, code: [0x41, 45, 0x06, 0x7f].concat(K, [0x41, 1, 0x08, 0, 0x07, 0, 0x41, 2, DROP, END, 0x6a, END]) },
        // The memory size after h() ran, below a vector.
        { name: 'm', type: 0, code: [].concat(K, [0x10, 0, DROP, DROP, 0x3f, 0, END]) },
    ],
    {
        imports: [[3, 101, 110, 118, 1, 104, 0, 0]],
        memory: [0, 1],
        tags: [[0, 1]],
    });
var action = () => 1;
var host = new WebAssembly.Instance(new WebAssembly.Module(HOST), { env: { h: () => action() } });
var x = host.exports;
function show(label, f) { try { print(label, f()) } catch (e) { print(label, 'threw', e && e.constructor ? e.constructor.name + ': ' + e.message.split(' (evaluating')[0] : String(e)) } }
show('host returns', () => x.f());
var sentinel = { tag: 'mine' };
action = () => { throw sentinel };
show('host throws', () => { try { x.f() } catch (e) { return e === sentinel } return 'no throw' });
show('wasm catches host', () => x.c());
show('wasm catches wasm', () => x.t());
show('slot reused in catch', () => x.s());
var depth = 0;
action = () => depth++ < 5 ? x.f() : 1;
show('host reenters', () => x.f());
action = () => 2147483647;
show('wraps', () => x.f());
var grown = new WebAssembly.Instance(new WebAssembly.Module(mod(
    [I32],
    [{ name: 'm', type: 0, code: [].concat(K, [0x41, 2, 0x40, 0, DROP, DROP, 0x3f, 0, END]) }],
    { memory: [0, 1] })));
show('grow under vector', () => grown.exports.m());
var total = 0;
action = () => 1;
for (var i = 0; i < 2000; i++) total += x.f() + x.c() + x.t() + x.m();
print('hot calls', total);

// Wasm calling vector code repeatedly, and tail position.
var CALLS = mod(
    [I32, [0x60, 1, 0x7f, 1, 0x7f]],
    [
        { type: 1, code: [].concat(K, [DROP, 0x20, 0, 0x41, 1, 0x6a, END]) },
        { name: 'r', type: 0, code: [0x03, 0x40, 0x20, 0, 0x10, 0, 0x22, 0, 0x41, 0xa0, 0x9c, 1, 0x48, 0x0d, 0, END, 0x20, 0, END], locals: [1, 1, 0x7f] },
        { name: 'u', type: 0, code: [].concat(K, [0x41, 33, 0x12, 0, END]) },
    ]);
var calls = new WebAssembly.Instance(new WebAssembly.Module(CALLS)).exports;
for (var i = 0; i < 20; i++) calls.r();
print('internal calls', calls.r(), calls.u());

var SIMD = one([0x41, 21].concat(K, [DROP, END]), I32);
WebAssembly.compile(SIMD).then(m => print('async compile', new WebAssembly.Instance(m).exports.f()))
    .then(() => WebAssembly.instantiate(SIMD))
    .then(r => print('async instantiate', r.instance.exports.f()))
    .then(() => WebAssembly.instantiate(one([0xfd])))
    .catch(e => print('async rejects', thrown(e)));
