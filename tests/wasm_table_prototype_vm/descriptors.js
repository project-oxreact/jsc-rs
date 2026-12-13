// WebAssembly.Table.prototype as a script reads it, in realms nothing has touched: the native
// shell lists the members of a prototype in the order of its table until a member is read, so
// every check here uses a realm of its own.
function d(o,k){var x=Object.getOwnPropertyDescriptor(o,k);return x?('v:'+typeof x.value+' w:'+x.writable+' e:'+x.enumerable+' c:'+x.configurable+(x.get?' get:'+x.get.name+'/'+x.get.length:'')+(x.set?' set':'')):'none'}
function fresh(){ return createGlobalObject().WebAssembly.Table.prototype }
print(Reflect.ownKeys(fresh()).map(String).join());
print(Object.keys(fresh()).join());
print(Object.getOwnPropertyNames(fresh()).join());
var o = createGlobalObject(), r = []; var t = new o.WebAssembly.Table({element:'externref', initial:1}); for (var k in t) r.push(k); print(r.join());
var P = fresh();
for (var k of ['length','grow','get','set','constructor']) print(k, d(P,k));
print(d(P, Symbol.toStringTag));
var g = Object.getOwnPropertyDescriptor(P,'length').get;
for (var f of [P.grow, P.get, P.set, g]) print(typeof f, f.name, f.length, d(f,'length'), d(f,'name'), Object.getOwnPropertyNames(f).join());
print(Object.getPrototypeOf(P) === Object.prototype, Object.isExtensible(P), Object.isFrozen(P));
var x = new WebAssembly.Table({element:'externref', initial:0});
print(x.hasOwnProperty('length'), x.hasOwnProperty('get'), Object.keys(x).length);
