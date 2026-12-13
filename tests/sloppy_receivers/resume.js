// SPDX-License-Identifier: BSD-3-Clause
let g = createGlobalObject();
let f = g.eval('(function() { return this; })');
let a = new Proxy(f, {}).call(2);
let b = f.bind('xx').call(2);
print(a instanceof g.Number, b instanceof g.String);
print(Reflect.apply(f, 3, []) instanceof g.Number);
let c = g.eval('(function*() { yield this; yield () => this; })').call(4n);
let v = c.next().value;
fullGC();
print(Object.getPrototypeOf(v) === g.BigInt.prototype, v === c.next().value());
let p = g.eval('(async function() { await 0; return this; })').call(Symbol('s'));
p.then(x => print(Object.getPrototypeOf(x) === g.Symbol.prototype));
