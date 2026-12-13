// WebAssembly.Module and its three functions as a script reads them, in realms nothing has touched:
// the native shell lists the properties of a constructor in the order of its table until one is
// read, so every check here uses a realm of its own.
function d(o,k){var x=Object.getOwnPropertyDescriptor(o,k);return x?('v:'+typeof x.value+' w:'+x.writable+' e:'+x.enumerable+' c:'+x.configurable+(x.get?' get':'')+(x.set?' set':'')):'none'}
function fresh(){ return createGlobalObject().WebAssembly.Module }
print(Reflect.ownKeys(fresh()).map(String).join());
print(Object.keys(fresh()).join());
print(Object.getOwnPropertyNames(fresh()).join());
var r = []; for (var k in fresh()) r.push(k); print(r.join());
var M = fresh();
for (var k of ['imports','exports','customSections','prototype','length','name']) print(k, d(M,k));
for (var f of [M.imports, M.exports, M.customSections]) print(typeof f, f.name, f.length, d(f,'length'), d(f,'name'), Object.getOwnPropertyNames(f).join(), Object.getPrototypeOf(f) === Function.prototype, f.hasOwnProperty('prototype'));
var o1 = createGlobalObject(), o2 = createGlobalObject();
print(o1.WebAssembly.Module.imports === o2.WebAssembly.Module.imports, o1.WebAssembly.Module.imports === WebAssembly.Module.imports);
print(Object.getPrototypeOf(o1.WebAssembly.Module.exports) === o1.Function.prototype, Object.getPrototypeOf(o1.WebAssembly.Module.exports) === Function.prototype);
var S = fresh(); S.exports = 1; print(d(S, 'exports'), Reflect.ownKeys(S).map(String).join());
var T = fresh(); delete T.customSections; print('customSections' in T, T.hasOwnProperty('imports'), typeof T.exports);
var U = fresh(); Object.defineProperty(U, 'imports', { value: 5 }); print(d(U, 'imports'), U.imports);
print(Reflect.ownKeys(WebAssembly.Module.prototype).map(String).join());
