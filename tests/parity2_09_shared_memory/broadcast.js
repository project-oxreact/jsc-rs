// What `$262.agent.broadcast` takes: a shared memory is shared, and the objects of WebAssembly
// that the structured clone refuses are refused with its error.
const wasm = new Uint8Array([0,0x61,0x73,0x6d,1,0,0,0,1,4,1,0x60,0,0,3,2,1,0,7,5,1,1,102,0,0,10,4,1,2,0,0x0b]);
const module = new WebAssembly.Module(wasm);
const cases = [
  ["shared memory", () => new WebAssembly.Memory({ initial: 1, maximum: 2, shared: true })],
  ["shared memory64", () => new WebAssembly.Memory({ initial: 1n, maximum: 2n, shared: true, address: "i64" })],
  ["plain memory", () => new WebAssembly.Memory({ initial: 1 })],
  ["table", () => new WebAssembly.Table({ initial: 1, element: "anyfunc" })],
  ["global", () => new WebAssembly.Global({ value: "i32" }, 1)],
  ["instance", () => new WebAssembly.Instance(module)],
  ["exported function", () => new WebAssembly.Instance(module).exports.f],
  ["tag", () => new WebAssembly.Tag({ parameters: [] })],
  ["exception", () => new WebAssembly.Exception(new WebAssembly.Tag({ parameters: [] }), [])],
  ["module", () => module],
  ["function", () => function () {}],
  ["symbol", () => Symbol()],
  ["shared array buffer", () => new SharedArrayBuffer(8)],
  ["number", () => 5],
  ["string", () => "text"],
  ["null", () => null],
];
for (const [label, make] of cases) {
  $262.agent.start(`$262.agent.receiveBroadcast(function (m, i) {
    $262.agent.report(String(m && m.constructor && m.constructor.name) + " " + typeof m + " " + i +
      (m instanceof WebAssembly.Memory ? " " + m.buffer.byteLength + " " + (m.buffer instanceof SharedArrayBuffer) : ""));
    $262.agent.leaving();
  });`);
  let thrown = null;
  try { $262.agent.broadcast(make(), 3); } catch (e) { thrown = e; }
  if (thrown) {
    print(label + ": threw " + thrown.name + ": " + thrown.message);
    $262.agent.broadcast(0, 0); // let the agent go
  }
  let r;
  while ((r = $262.agent.getReport()) === null) $262.agent.sleep(2);
  print(label + ": " + (thrown ? "(released) " : "") + r);
}
