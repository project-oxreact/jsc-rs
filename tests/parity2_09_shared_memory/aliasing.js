// Real aliasing of one shared WebAssembly.Memory across agents.
function setup() {
function u(n){var o=[];do{var b=n&127;n=n>>>7;if(n)b|=128;o.push(b)}while(n);return o}
function nm(t){return [t.length].concat(Array.from(t).map(function(c){return c.charCodeAt(0)}))}
function sec(id,b){return [id].concat(u(b.length),b)}
function vec(items){return u(items.length).concat([].concat.apply([],items))}
var FE=0xfe;
var types = sec(1, vec([
  [0x60,2,0x7f,0x7f,1,0x7f],
  [0x60,1,0x7f,1,0x7f],
  [0x60,3,0x7f,0x7f,0x7e,1,0x7f],
  [0x60,0,1,0x7f],
  [0x60,3,0x7f,0x7f,0x7f,1,0x7f],
]));
var imp = sec(2, vec([ nm("env").concat(nm("mem"),[2,3,1,4]) ]));
var bodies = [
  [0x20,0,0x20,1,FE,0x1e,2,0],
  [0x20,0,0x20,1,0x20,2,FE,0x01,2,0],
  [0x20,0,0x20,1,FE,0x00,2,0],
  [0x20,0,FE,0x10,2,0],
  [0x20,0,0x20,1,FE,0x17,2,0,0x41,0],
  [0x20,0,0x40,0],
  [0x3f,0],
  [0x20,0,0x28,2,0],
  [0x20,0,0x20,1,0x36,2,0,0x41,0],
  [0x20,0,0x20,1,0x20,2,FE,0x48,2,0],
];
var funcTypes=[0,2,0,1,0,1,3,1,0,4];
var names=["add","wait","notify","load","store","grow","size","plain","plainStore","cmpxchg"];
function body(code){ var c=[0].concat(code,[0x0b]); return u(c.length).concat(c); }
var funcsec = sec(3, vec(funcTypes.map(function(t){return [t]})));
var exps = sec(7, vec(names.map(function(n,i){return nm(n).concat([0,i])})));
var code = sec(10, vec(bodies.map(body)));
var wasm = new Uint8Array([0,0x61,0x73,0x6d,1,0,0,0].concat(types,imp,funcsec,exps,code));
return function(mem){ return new WebAssembly.Instance(new WebAssembly.Module(wasm), {env:{mem:mem}}).exports; };
}
var inst = setup();
var SETUP = "var inst = (" + setup + ")();";
function collect(n) { var out = []; while (out.length < n) { var r = $262.agent.getReport(); if (r === null) $262.agent.sleep(5); else out.push(String(r)); } return out.sort(); }
function agent(body) { $262.agent.start(SETUP + "$262.agent.receiveBroadcast(function(m, idx) {" + body + "; $262.agent.leaving(); });"); }

var mem = new WebAssembly.Memory({ initial: 1, maximum: 4, shared: true });
var i32 = new Int32Array(mem.buffer);
var x = inst(mem);

// A: JS views alias in both directions, and the memory is the same kind of object.
agent(`var a = new Int32Array(m.buffer);
  $262.agent.report("A1 " + (m instanceof WebAssembly.Memory) + " " + (m.buffer instanceof SharedArrayBuffer) + " " + Atomics.load(a, 0) + " " + (m !== null));
  Atomics.store(a, 1, 99);
  new Uint8Array(m.buffer)[8] = 5;
  $262.agent.report("A2 " + inst(m).load(0) + " " + inst(m).plain(0));`);
Atomics.store(i32, 0, 42);
$262.agent.broadcast(mem);
print(collect(2).join("|"));
print("A main", Atomics.load(i32, 1), new Uint8Array(mem.buffer)[8], x.load(4), x.plain(4), x.load(8));

// B: wasm atomics from the three agents and the main thread add up.
var N = 300;
for (var k = 0; k < 3; k++)
  agent(`var e = inst(m); for (var i = 0; i < ${N}; i++) e.add(64, 1); $262.agent.report("B done")`);
$262.agent.broadcast(mem);
for (var i = 0; i < N; i++) x.add(64, 1);
print(collect(3).join("|"), "total", x.load(64), Atomics.load(i32, 16));

// C: wait in an agent through wasm, notify from the main thread.
agent(`var e = inst(m); $262.agent.report("C woke " + e.wait(128, 0, -1n))`);
$262.agent.broadcast(mem);
var woke = 0, tries = 0;
while ((woke = x.notify(128, 1)) === 0 && tries++ < 2000) $262.agent.sleep(2);
print("C notified", woke, collect(1).join("|"));

// D: Atomics.wait on a typed array of the memory's buffer, notified by wasm.
agent(`var a = new Int32Array(m.buffer); $262.agent.report("D " + Atomics.wait(a, 40, 0, 5000))`);
$262.agent.broadcast(mem);
woke = 0; tries = 0;
while ((woke = x.notify(160, 1)) === 0 && tries++ < 2000) $262.agent.sleep(2);
print("D notified", woke, collect(1).join("|"));

// E: grow from an agent; the other sides see the new size, old views keep theirs.
var before = mem.buffer;
agent(`var e = inst(m); var old = e.grow(1); $262.agent.report("E " + old + " " + e.size() + " " + m.buffer.byteLength)`);
$262.agent.broadcast(mem);
print(collect(1).join("|"));
print("E main", x.size(), mem.buffer.byteLength, before.byteLength, mem.buffer !== before, new Int32Array(mem.buffer)[16]);
print("E grow again", mem.grow(1), x.size(), (function(){ try { mem.grow(5); } catch (e) { return e.name; } return "no" })());

// F: plain and compare-exchange access cross agents.
agent(`var e = inst(m); e.plainStore(200, 1234); $262.agent.report("F " + e.cmpxchg(204, 0, 77) + " " + e.cmpxchg(204, 0, 88))`);
$262.agent.broadcast(mem);
print(collect(1).join("|"), x.plain(200), x.load(204));

// G: lifetime: the agent keeps the memory while the main thread lets it go, and the
// other way round.
var keep = 0;
agent(`$262.agent.sleep(50); var e = inst(m); e.add(300, 5); $262.agent.report("G " + e.load(300) + " " + e.size())`);
$262.agent.broadcast(mem);
mem = null; x = null; i32 = null; before = null;
if (typeof gc === "function") gc();
print(collect(1).join("|"));
