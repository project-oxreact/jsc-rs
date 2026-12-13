// The namespace, its functions and its prototypes as a script reads them: descriptors, names, lengths,
// key order, tags, identity across realms and the realm of the exceptions. One program, compared with
// what the pinned native shell prints (descriptors.golden).
function d(o,k){var x=Object.getOwnPropertyDescriptor(o,k);return x?('v:'+typeof x.value+' w:'+x.writable+' e:'+x.enumerable+' c:'+x.configurable+(x.get?' get':'')+(x.set?' set':'')):'none'}
print(typeof WebAssembly, d(globalThis,'WebAssembly'));
print(d(WebAssembly,Symbol.toStringTag), WebAssembly[Symbol.toStringTag]);
print(Object.getPrototypeOf(WebAssembly)===Object.prototype);
for (var k of ['CompileError','Global','Instance','LinkError','Memory','Module','RuntimeError','Table','compile','instantiate','validate']) print(k, d(WebAssembly,k), typeof WebAssembly[k], WebAssembly[k].length, WebAssembly[k].name);
var f=WebAssembly.Module.imports;
print(typeof f, f.length, f.name, d(f,'length'), d(f,'name'), Object.getOwnPropertyNames(f).join(), Object.getPrototypeOf(f)===Function.prototype);
print(Object.getOwnPropertyNames(WebAssembly.Module).join(), d(WebAssembly.Module,'prototype'));
for (var n of ['imports','exports','customSections']) print(n, d(WebAssembly.Module,n), WebAssembly.Module[n].length, WebAssembly.Module[n].name);
try { new f() } catch(e){ print(e.name, e.message) }
try { f() } catch(e){ print(e.name, e.message) }
try { f.call(null) } catch(e){ print(e.name, e.message) }
try { f.call(null, 1) } catch(e){ print(e.name, e.message) }
try { WebAssembly.Module.imports({}) } catch(e){ print(e.name, e.message) }
var M = new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0]));
print(f(M).length, f.call(null,M).length, f.apply(null,[M]).length, f(...[M]).length, Reflect.apply(f,null,[M]).length);
print(M instanceof WebAssembly.Module, Object.getPrototypeOf(M)===WebAssembly.Module.prototype, Object.prototype.toString.call(M));
print(WebAssembly.Module.prototype.constructor===WebAssembly.Module, d(WebAssembly.Module.prototype,'constructor'), d(WebAssembly.Module.prototype, Symbol.toStringTag));
var o = createGlobalObject();
print(o.WebAssembly===WebAssembly, o.WebAssembly.Module===WebAssembly.Module, o.WebAssembly.Module.imports===f);
try { o.WebAssembly.Module.imports.call(null, 1) } catch(e){ print(e.constructor===o.TypeError, e.constructor===TypeError, e.name) }
try { Reflect.apply(o.WebAssembly.Module.imports, null, [1]) } catch(e){ print(e.constructor===o.TypeError, e.constructor===TypeError, e.name) }
print(o.WebAssembly.Module.imports(M) instanceof Array, o.WebAssembly.Module.imports(M).constructor===o.Array);
print(f(M).constructor===Array);
