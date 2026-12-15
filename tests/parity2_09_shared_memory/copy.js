// Two shared memories copied into each other from two agents at once must not deadlock,
// and a memory that is full of one agent's writes is read whole by the other.
function setup() {
function u(n){var o=[];do{var b=n&127;n=n>>>7;if(n)b|=128;o.push(b)}while(n);return o}
function nm(t){return [t.length].concat(Array.from(t).map(function(c){return c.charCodeAt(0)}))}
function sec(id,b){return [id].concat(u(b.length),b)}
function vec(items){return u(items.length).concat([].concat.apply([],items))}
var types = sec(1, vec([[0x60,3,0x7f,0x7f,0x7f,0]]));
var imp = sec(2, vec([ nm("env").concat(nm("a"),[2,3,1,4]), nm("env").concat(nm("b"),[2,3,1,4]) ]));
var funcsec = sec(3, vec([[0],[0]]));
var exps = sec(7, vec([nm("ab").concat([0,0]), nm("ba").concat([0,1])]));
function body(code){ var c=[0].concat(code,[0x0b]); return u(c.length).concat(c); }
var code = sec(10, vec([
  body([0x20,0,0x20,1,0x20,2,0xfc,0x0a,0,1]),
  body([0x20,0,0x20,1,0x20,2,0xfc,0x0a,1,0]),
]));
var wasm = new Uint8Array([0,0x61,0x73,0x6d,1,0,0,0].concat(types,imp,funcsec,exps,code));
return function(a, b){ return new WebAssembly.Instance(new WebAssembly.Module(wasm), {env:{a:a,b:b}}).exports; };
}
var inst = setup();
var SETUP = "var inst = (" + setup + ")();";
var A = new WebAssembly.Memory({ initial: 1, maximum: 2, shared: true });
var B = new WebAssembly.Memory({ initial: 1, maximum: 2, shared: true });
var a8 = new Uint8Array(A.buffer), b8 = new Uint8Array(B.buffer);
for (var i = 0; i < 256; i++) { a8[i] = 1; b8[i] = 2; }
$262.agent.start(SETUP + `$262.agent.receiveBroadcast(function(a) { $262.agent.receiveBroadcast(function(b) {
  var e = inst(a, b);   // its "ab" copies b into a; the main thread's "ba" copies A into B
  for (var i = 0; i < 400; i++) e.ab(0, 0, 256);
  $262.agent.report("agent done");
  $262.agent.leaving();
}); });`);
$262.agent.broadcast(A);
$262.agent.broadcast(B);
var x = inst(A, B);
for (var i = 0; i < 400; i++) x.ba(0, 0, 256);   // copies A into B
var r; while ((r = $262.agent.getReport()) === null) $262.agent.sleep(5);
print(r);
// every byte is still one of the two values that were copied, and the sizes are intact
var ok = true;
for (var i = 0; i < 256; i++) if ((a8[i] !== 1 && a8[i] !== 2) || (b8[i] !== 1 && b8[i] !== 2)) ok = false;
print("bytes valid", ok, a8.length, b8.length);
// out-of-bounds copy traps and leaves both alone
try { x.ab(0, 65530, 100); print("no trap"); } catch (e) { print(e.name, e.message); }
