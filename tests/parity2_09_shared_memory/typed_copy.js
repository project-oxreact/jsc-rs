// Typed-array copies between the buffers of two shared memories, in opposite directions from
// two agents at once, never wait on each other; neither do atomics on both.
var A = new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true });
var B = new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true });
var body = `function (a, b) {
  var x = new Int32Array(a.buffer), y = new Int32Array(b.buffer);
  for (var i = 0; i < 300; i++) {
    x.set(y.subarray(0, 64), 64);        // y -> x
    y.copyWithin(0, 128, 192);
    var s = y.slice(0, 32);              // a copy of a shared view
    x.set(s, 0);
    Atomics.add(x, 600, 1);
    Atomics.add(y, 600, 1);
  }
}`;
// each agent names the memories in its own order
$262.agent.start(`var m = []; $262.agent.receiveBroadcast(function(p) { m.push(p); $262.agent.receiveBroadcast(function(q) { m.push(q);
  (${body})(m[0], m[1]); $262.agent.report("done ab"); $262.agent.leaving(); }); });`);
$262.agent.start(`var m = []; $262.agent.receiveBroadcast(function(p) { m.push(p); $262.agent.receiveBroadcast(function(q) { m.push(q);
  (${body})(m[1], m[0]); $262.agent.report("done ba"); $262.agent.leaving(); }); });`);
$262.agent.broadcast(A);
$262.agent.broadcast(B);
var out = [];
while (out.length < 2) { var r = $262.agent.getReport(); if (r === null) $262.agent.sleep(5); else out.push(String(r)); }
print(out.sort().join("|"));
var x = new Int32Array(A.buffer), y = new Int32Array(B.buffer);
print("counters", Atomics.load(x, 600), Atomics.load(y, 600));
