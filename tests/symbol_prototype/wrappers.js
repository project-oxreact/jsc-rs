// Symbol wrapper objects: Object(symbol), new Object(symbol), identity, what
// scripts can see of them, and where they behave as the symbol.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var s = Symbol("d"), P = Symbol.prototype;
show("object", function () { var w = Object(s); return typeof w + " " + (w === s) + " " + (w == s) + " " + (w.valueOf() === s) + " " + w.toString() + " " + w.description + " " + (Object.getPrototypeOf(w) === P); });
show("new Object", function () { return typeof new Object(s) + " " + (new Object(s).valueOf() === s); });
show("constructor", function () { return Object(s).constructor === Symbol; });
show("identity", function () { return (Object(s) === Object(s)) + " " + (Object(s) == Object(s)) + " " + (Object(s) != Object(s)); });
show("same wrapper", function () { var w = Object(s); return (w === w) + " " + (w == w) + " " + (w.valueOf() === w.valueOf()); });
show("symbol and wrapper", function () { return (s == Object(s)) + " " + (Object(s) == s) + " " + (s === Object(s)) + " " + (Object(s) != s) + " " + (s != Object(s)); });
show("other symbol", function () { return (Symbol("d") == Object(s)) + " " + (Object(s) == Object(Symbol("d"))); });
show("loose against others", function () { return (Object(s) == 1) + " " + (Object(s) == "d") + " " + (Object(s) == null) + " " + (Object(s) == undefined) + " " + (Object(s) == {}); });
show("well-known", function () { var w = Object(Symbol.iterator); return w.description + " " + w.toString() + " " + (w.valueOf() === Symbol.iterator); });
show("tag", function () { return Object(s)[Symbol.toStringTag] + " " + Object(s)[Symbol.toPrimitive]("default").toString(); });
show("extensible", function () { return Object.isExtensible(Object(s)) + " " + Object.getOwnPropertyNames(Object(s)).length; });
show("hidden", function () { return Object.getOwnPropertySymbols(Object(s)).length + " " + Reflect.ownKeys(Object(s)).length + " " + Object.entries(Object(s)).length + " " + JSON.stringify(Object.getOwnPropertyDescriptors(Object(s))); });
show("assign", function () { var o = Object.assign({}, Object(s)); return Object.keys(o).length + " " + Object.getOwnPropertySymbols(o).length; });
show("for in", function () { var n = 0; for (var k in Object(s)) n++; return n; });
show("keys", function () { var w = Object(s); w.x = 1; return Object.keys(w).join() + " " + JSON.stringify([Object(s)]) + JSON.stringify({a: Object(s)}); });
show("boolean", function () { return !!Object(s) + " " + (Object(s) ? 1 : 2) + " " + typeof Object(s).valueOf(); });
show("array", function () { return Array.isArray(Object(s)); });
show("map", function () { var w = Object(s); var m = new Map([[w, 1]]); return m.get(w) + " " + m.get(Object(s)) + " " + m.has(s) + " " + new Set([Object(s), s]).size; });
show("includes", function () { return [Object(s)].includes(s) + " " + [s].indexOf(Object(s)) + " " + [s].includes(Object(s)); });
show("property key", function () { var o = {}; o[Object(s)] = 1; return Object.getOwnPropertySymbols(o).length + " " + o[s] + " " + o[Object(s)] + " " + JSON.stringify(o); });
show("property key operators", function () { var o = {}; o[s] = 3; return (Object(s) in o) + " " + o.hasOwnProperty(Object(s)) + " " + Object.getOwnPropertyDescriptor(o, Object(s)).value + " " + delete o[Object(s)] + " " + (s in o); });
show("distinct wrappers", function () { var a = Object(s), b = Object(s); a.x = 1; return b.x + " " + a.x; });
