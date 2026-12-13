// WebAssembly.Memory.prototype as a script reads it, in realms nothing has touched: the native
// shell lists the members of a prototype in the order of its table until a member is read, so
// every check here uses a realm of its own.
function d(o,k){var x=Object.getOwnPropertyDescriptor(o,k);return x?('v:'+typeof x.value+' w:'+x.writable+' e:'+x.enumerable+' c:'+x.configurable+(x.get?' get:'+x.get.name+'/'+x.get.length:'')+(x.set?' set':'')):'none'}
function fresh(){ return createGlobalObject().WebAssembly.Memory.prototype }
print(Reflect.ownKeys(fresh()).map(String).join());
print(Object.keys(fresh()).join());
print(Object.getOwnPropertyNames(fresh()).join());
var o = createGlobalObject(), r = []; var m = new o.WebAssembly.Memory({initial:1, maximum:2}); for (var k in m) r.push(k); print(r.join());
var P = fresh();
for (var k of ['grow','buffer','toFixedLengthBuffer','toResizableBuffer','constructor']) print(k, d(P,k));
print(d(P, Symbol.toStringTag));
var f = P.grow, g = Object.getOwnPropertyDescriptor(P,'buffer').get;
print(typeof f, f.name, f.length, d(f,'length'), d(f,'name'), Object.getOwnPropertyNames(f).join(), Object.getPrototypeOf(f)===Function.prototype);
print(typeof g, g.name, g.length, d(g,'length'), d(g,'name'), Object.getOwnPropertyNames(g).join(), Object.getPrototypeOf(g)===Function.prototype);
print(P.toFixedLengthBuffer.length, P.toFixedLengthBuffer.name, P.toResizableBuffer.length, P.toResizableBuffer.name);
print(Object.getPrototypeOf(P) === Object.prototype, Object.isExtensible(P), Object.isFrozen(P));
print(new WebAssembly.Memory({initial:0}).hasOwnProperty('buffer'), Object.keys(new WebAssembly.Memory({initial:0})).length);
