// WebAssembly.Global.prototype as a script reads it, in realms nothing has touched: the native
// shell lists the members of a prototype in the order of its table until a member is read, so
// every check here uses a realm of its own.
function d(o,k){var x=Object.getOwnPropertyDescriptor(o,k);return x?('v:'+typeof x.value+' w:'+x.writable+' e:'+x.enumerable+' c:'+x.configurable+(x.get?' get:'+x.get.name+'/'+x.get.length:'')+(x.set?' set:'+x.set.name+'/'+x.set.length:'')):'none'}
function fresh(){ return createGlobalObject().WebAssembly.Global.prototype }
print(Reflect.ownKeys(fresh()).map(String).join());
print(Object.keys(fresh()).join());
print(Object.getOwnPropertyNames(fresh()).join());
var o = createGlobalObject(), r = []; var g = new o.WebAssembly.Global({value:'i32'}, 1); for (var k in g) r.push(k); print(r.join());
var P = fresh();
for (var k of ['valueOf','value','constructor']) print(k, d(P,k));
print(d(P, Symbol.toStringTag));
var acc = Object.getOwnPropertyDescriptor(P,'value');
for (var f of [P.valueOf, acc.get, acc.set]) print(typeof f, f.name, f.length, d(f,'length'), d(f,'name'), Object.getOwnPropertyNames(f).join(), 'prototype' in f);
print(Object.getPrototypeOf(P) === Object.prototype, Object.isExtensible(P), Object.isFrozen(P));
var x = new WebAssembly.Global({value:'i32'}, 1);
print(x.hasOwnProperty('value'), x.hasOwnProperty('valueOf'), Object.keys(x).length);
