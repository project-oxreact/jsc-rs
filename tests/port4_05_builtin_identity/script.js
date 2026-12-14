function run(name, f) { try { print(name, String(f()), '|'); } catch (e) { print(name, 'threw', e.constructor.name, e.message, '|'); } }
var tag = Object.prototype.toString;
run('bigint', () => [tag.call(1n), tag.call(Object(1n)), Object(2n).toString()].join());
for (var v of [undefined, null, 86, 'x', {}]) {
  Object.defineProperty(BigInt.prototype, Symbol.toStringTag, {value: v, configurable: true});
  run('tag ' + String(v), () => [tag.call(1n), tag.call(Object(1n))].join());
}
run('indices', () => { var i = /./d.exec('a').indices; return [Object.keys(i), JSON.stringify(Object.getOwnPropertyDescriptor(i, 'groups')), 'groups' in i, i.groups].join(' '); });
run('named indices', () => { var r = /(?<a>.)/d.exec('b'); return [Object.keys(r), Object.keys(r.indices), r.indices.groups.a].join(' '); });
var saved = {};
for (var name of ['toString', 'valueOf', 'hasOwnProperty', 'isPrototypeOf', 'propertyIsEnumerable', 'toLocaleString', '__defineGetter__', '__lookupGetter__']) saved[name] = Object.getOwnPropertyDescriptor(Object.prototype, name);
var define = Object.defineProperty, p = Object.prototype;
delete p.toString;
run('deleted toString literal', () => ({}).toString());
run('deleted toString home', () => Object.prototype.toString());
run('deleted toString alias', () => { var o = Object.prototype; return o.toString(); });
delete p.hasOwnProperty;
run('deleted has', () => Object.prototype.hasOwnProperty('x'));
run('deleted has literal', () => ({x: 1}).hasOwnProperty('x'));
run('deleted has string', () => 'ab'.hasOwnProperty('length'));
delete p.isPrototypeOf;
run('deleted isPrototypeOf', () => ({}).isPrototypeOf({}));
delete p.propertyIsEnumerable;
run('deleted propertyIsEnumerable', () => ({a: 1}).propertyIsEnumerable('a'));
delete p.valueOf;
run('deleted valueOf', () => ({}).valueOf());
delete p.__defineGetter__;
run('deleted defineGetter', () => ({}).__defineGetter__('x', () => 1));
delete p.__lookupGetter__;
run('deleted lookupGetter', () => ({}).__lookupGetter__('x'));
for (var k in saved) define(p, k, saved[k]);
for (var name in saved) define(p, name, saved[name]);
run('restored', () => [({x: 1}).hasOwnProperty('x'), ({}).toString()].join());
run('own override', () => ({hasOwnProperty() { return 'mine'; }}).hasOwnProperty('x'));
run('null proto', () => Object.create(null).hasOwnProperty('x'));
run('null proto toString', () => Object.create(null).toString());
