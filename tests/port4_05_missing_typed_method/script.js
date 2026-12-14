function run(f) { try { print(String(f())); } catch (e) { print(e.constructor.name, e.message); } }
var makers = [() => new ArrayBuffer(4), () => new SharedArrayBuffer(4), () => new Uint8Array(4), () => new Int32Array(2), () => new BigInt64Array(1), () => new Float64Array(1), () => new DataView(new ArrayBuffer(2))];
for (var make of makers) {
  var v = make();
  run(() => v.foo());
  run(() => v.sliceToImmutable());
  run(() => v.push(1));
  run(() => v['jo' + 'in']());
  run(() => v.charAt(0));
  run(() => v.getInt8(0));
}
run(() => { var a = new Uint8Array(2); Object.setPrototypeOf(a, null); return a.at(0); });
run(() => { var a = new ArrayBuffer(2); Object.setPrototypeOf(a, {}); return a.slice(0); });
run(() => { var a = new Uint8Array(2); Object.setPrototypeOf(a, Array.prototype); return a.join('-'); });
run(() => { var p = Object.getPrototypeOf(Uint8Array.prototype); delete p.join; return new Uint8Array(1).join(); });
run(() => { delete ArrayBuffer.prototype.slice; return new ArrayBuffer(1).slice(0); });
run(() => { delete DataView.prototype.getInt8; return new DataView(new ArrayBuffer(1)).getInt8(0); });
