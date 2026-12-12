function t(label, f) { }
var s = Symbol("desc"), e = Symbol(), u = Symbol(undefined), n = Symbol(null), num = Symbol(12), emp = Symbol("");
print(typeof s, typeof Symbol, String(s), String(e), String(u), String(n), String(num), String(emp));
print(s.toString(), e.toString(), s.description, e.description, emp.description, typeof e.description, num.description);
print(s === s, s == s, s === Symbol("desc"), s == Symbol("desc"), s !== s, s != s, s == "desc", s === "desc", s == 1, s == null, s == undefined);
print(Symbol.for("a") === Symbol.for("a"), Symbol.for("a") === Symbol("a"), Symbol.keyFor(Symbol.for("a")), Symbol.keyFor(s), "[" + Symbol.keyFor(Symbol.for("")) + "]");
print(Symbol.for("a").description, Symbol.for().description, Symbol.for(5) === Symbol.for("5"), Symbol.for(undefined).description, Symbol.for(null).description);
function err(f) { try { return String(f()); } catch (x) { return x.name + ": " + x.message; } }
var o = {};
try { print(s + ""); } catch (x) { print(x.name + ": " + x.message); }
try { print("" + s); } catch (x) { print(x.name + ": " + x.message); }
try { print(`${s}`); } catch (x) { print(x.name + ": " + x.message); }
try { print(+s); } catch (x) { print(x.name + ": " + x.message); }
try { print(s * 2); } catch (x) { print(x.name + ": " + x.message); }
try { print(s - 1); } catch (x) { print(x.name + ": " + x.message); }
try { print(-s); } catch (x) { print(x.name + ": " + x.message); }
try { print(s < 1); } catch (x) { print(x.name + ": " + x.message); }
try { print(s < s); } catch (x) { print(x.name + ": " + x.message); }
try { print(Number(s)); } catch (x) { print(x.name + ": " + x.message); }
try { print(parseInt(s)); } catch (x) { print(x.name + ": " + x.message); }
try { print(isNaN(s)); } catch (x) { print(x.name + ": " + x.message); }
try { print([s].join()); } catch (x) { print(x.name + ": " + x.message); }
try { print(String([s])); } catch (x) { print(x.name + ": " + x.message); }
try { print(new Symbol()); } catch (x) { print(x.name + ": " + x.message); }
try { print(Symbol(s)); } catch (x) { print(x.name + ": " + x.message); }
try { print(Symbol.for(s)); } catch (x) { print(x.name + ": " + x.message); }
try { print(Symbol.keyFor("a")); } catch (x) { print(x.name + ": " + x.message); }
try { print(Symbol.keyFor()); } catch (x) { print(x.name + ": " + x.message); }
try { print(s ? "t" : "f", !s, !!s, s && 1, (s || 2) === s); } catch (x) { print(x.name + ": " + x.message); }
try { print(s + 1); } catch (x) { print(x.name + ": " + x.message); }
try { print(s.length, s.foo, s.valueOf() === s); } catch (x) { print(x.name + ": " + x.message); }
try { print(s.trim()); } catch (x) { print(x.name + ": " + x.message); }
try { print(s); } catch (x) { print(x.name + ": " + x.message); }
try { print("a", [s].length, "b"); } catch (x) { print(x.name + ": " + x.message); }
try { print(JSON.stringify(s), JSON.stringify({a: s, b: 1}), JSON.stringify([s, 1]), JSON.stringify({[s]: 1, c: 2}), JSON.stringify([s])); } catch (x) { print(x.name + ": " + x.message); }
var k = Symbol("k"), k2 = Symbol("k");
o[k] = 1; o[k2] = 2; o.str = 3;
print(o[k], o[k2], k in o, Symbol("k") in o, Object.keys(o).join());
var lit = {[k]: "lit", plain: 1}; print(lit[k], Object.keys(lit).join());
print(delete o[k], o[k], k in o, o[k2]);
var syms = Object.getOwnPropertySymbols(o); print(syms.length, syms[0] === k2, syms[0].toString());
print(Reflect.ownKeys(o).length, Reflect.ownKeys(o)[0], Reflect.ownKeys(o)[1] === k2);
var ord = {}; var a1 = Symbol("a1"), a2 = Symbol("a2"); ord[a2] = 1; ord.z = 1; ord[a1] = 1; ord[1] = 1;
print(Reflect.ownKeys(ord).map ? "" : "", Reflect.ownKeys(ord).length, String(Reflect.ownKeys(ord)[0]), String(Reflect.ownKeys(ord)[1]), String(Reflect.ownKeys(ord)[2]), String(Reflect.ownKeys(ord)[3]));
print(Object.getOwnPropertyNames(ord).join(), Object.getOwnPropertySymbols(ord).length);
for (var key in ord) print("forin", key);
var ds = {}; Object.defineProperty(ds, k, {value: 5, enumerable: false}); print(ds[k], Object.getOwnPropertySymbols(ds).length, Object.getOwnPropertyDescriptor(ds, k).value, Object.getOwnPropertyDescriptor(ds, k).enumerable);
var as = Object.assign({}, o); print(as[k2], Object.getOwnPropertySymbols(as).length);
print(Object.hasOwn(o, k2), Object.hasOwn(o, k), Object.isFrozen(Object.freeze(o)));
print(JSON.stringify(o));
var cp = {[k]: 1}; cp[k] = 2; print(cp[k]);
print(Symbol.keyFor(Symbol.for("x y")), Symbol("a b").toString(), Symbol("é").description);
