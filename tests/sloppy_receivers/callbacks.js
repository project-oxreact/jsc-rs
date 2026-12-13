// SPDX-License-Identifier: BSD-3-Clause
let g = createGlobalObject();
let f = g.eval("(function() { return this; })");
let p = new Proxy(f, { apply(t, x, a) { print(typeof x); return Reflect.apply(t, x, a); } });
print(p.apply("x", []) instanceof g.String);
let z;
new Map([[1, 1]]).forEach(function() { z = this; }, 4);
print(typeof z, z.valueOf());
new Uint8Array([2]).map(function() { print(typeof this, this.valueOf()); return 1; }, 3);
let a = Array.from([1, 2], f, 3);
print(a[0] instanceof g.Number, a[0] !== a[1]);
print(true.valueOf.call(false));
Promise.resolve(1).then(f.bind(false)).then(x => print(x instanceof g.Boolean));
