// A memory the module defines (and exports) is shared as well; the main thread waits on it
// and an agent wakes it, through the API and through the views.
function u(n){var o=[];do{var b=n&127;n=n>>>7;if(n)b|=128;o.push(b)}while(n);return o}
function nm(t){return [t.length].concat(Array.from(t).map(function(c){return c.charCodeAt(0)}))}
function sec(id,b){return [id].concat(u(b.length),b)}
function vec(items){return u(items.length).concat([].concat.apply([],items))}
var types = sec(1, vec([[0x60,1,0x7f,1,0x7f]]));
var funcsec = sec(3, vec([[0]]));
var mem = sec(5, vec([[3,1,2]]));
var exps = sec(7, vec([nm("m").concat([2,0]), nm("inc").concat([0,0])]));
var body = [0,0x20,0,0x41,1,0xfe,0x1e,2,0,0x0b];
var code = sec(10, vec([u(body.length).concat(body)]));
var wasm = new Uint8Array([0,0x61,0x73,0x6d,1,0,0,0].concat(types,funcsec,mem,exps,code));
var ex = new WebAssembly.Instance(new WebAssembly.Module(wasm)).exports;
print(ex.m instanceof WebAssembly.Memory, ex.m.buffer instanceof SharedArrayBuffer, ex.m.buffer.byteLength);
$262.agent.start(`$262.agent.receiveBroadcast(function(m) {
  var a = new Int32Array(m.buffer);
  Atomics.add(a, 4, 10);
  // wake the main thread, which waits at index 8
  while (Atomics.notify(a, 8, 1) === 0) $262.agent.sleep(1);
  var before = m.buffer.byteLength;
  m.grow(1);
  $262.agent.report("agent " + a[4] + " " + before + " " + m.buffer.byteLength);
  $262.agent.leaving();
});`);
$262.agent.broadcast(ex.m);
var view = new Int32Array(ex.m.buffer);
print("wait", Atomics.wait(view, 8, 0, 5000));
var r; while ((r = $262.agent.getReport()) === null) $262.agent.sleep(2);
print(r);
print("main", ex.inc(16), Atomics.load(view, 4), view.length, new Int32Array(ex.m.buffer).length, ex.m.buffer.byteLength);
print((function(){ try { ex.m.grow(1); } catch (e) { return e.name + ": " + e.message; } return "grew"; })());
