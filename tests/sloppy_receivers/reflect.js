// SPDX-License-Identifier: BSD-3-Clause
let f = function() { return this; };
let b = new Proxy(f, {}).bind(1);
print(b() instanceof Number, b() !== b());
let z = new Proxy(f, { apply(t, x, args) { return t.call(x); } });
print(z.bind(false)() instanceof Boolean);
let v = Reflect.get({ get x() { return this; } }, 'x', 'hi');
print(typeof v, v.valueOf());
let set;
print(Reflect.set({ set k(x) { set = this; } }, 'k', 1, 2n), typeof set, set.valueOf());
