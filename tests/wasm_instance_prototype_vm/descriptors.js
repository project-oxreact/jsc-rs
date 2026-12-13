// WebAssembly.Instance.prototype as a script reads it, in realms nothing has touched: the native
// shell lists the members of a prototype in the order of its table until a member is read, so
// every check here uses a realm of its own.
function d(o,k){var x=Object.getOwnPropertyDescriptor(o,k);return x?('v:'+typeof x.value+' w:'+x.writable+' e:'+x.enumerable+' c:'+x.configurable+(x.get?' get:'+x.get.name+'/'+x.get.length:'')+(x.set?' set':'')):'none'}
function fresh(){ return createGlobalObject().WebAssembly.Instance.prototype }
print(Reflect.ownKeys(fresh()).map(String).join());
print(Object.keys(fresh()).join());
print(Object.getOwnPropertyNames(fresh()).join());
var P = fresh();
for (var k of ['exports','constructor']) print(k, d(P,k));
print(d(P, Symbol.toStringTag));
var get = Object.getOwnPropertyDescriptor(P,'exports').get;
print(typeof get, get.name, get.length, d(get,'length'), d(get,'name'), Object.getOwnPropertyNames(get).join(), 'prototype' in get);
print(Object.getPrototypeOf(P) === Object.prototype, Object.isExtensible(P), Object.isFrozen(P));
