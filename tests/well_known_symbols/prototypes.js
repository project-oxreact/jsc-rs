// The symbol-keyed properties of the built-in prototypes and what they are:
// iterator aliases, toStringTag values, their descriptors, and tag-aware strings.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
function desc(o, k) { var d = Object.getOwnPropertyDescriptor(o, k); return d === undefined ? "none" : [typeof d.value, d.writable, d.enumerable, d.configurable].join("/"); }
var mp = Map.prototype, sp = Set.prototype;
show("map syms", function () { return Object.getOwnPropertySymbols(mp).length; });
show("map symbols", function () { var s = Object.getOwnPropertySymbols(mp); return s.length + " " + s[0].toString() + " " + s[1].toString(); });
show("set symbols", function () { var s = Object.getOwnPropertySymbols(sp); return s.length + " " + s[0].toString() + " " + s[1].toString(); });
show("map iter id", function () { return mp[Symbol.iterator] === mp.entries; });
show("set iter id", function () { return sp[Symbol.iterator] === sp.values; });
show("set keys id", function () { return sp.keys === sp.values; });
show("map tag", function () { return mp[Symbol.toStringTag] + " " + sp[Symbol.toStringTag]; });
show("map desc iter", function () { return desc(mp, Symbol.iterator); });
show("map desc tag", function () { return desc(mp, Symbol.toStringTag) + " " + Object.getOwnPropertyDescriptor(mp, Symbol.toStringTag).value; });
show("set desc iter", function () { return desc(sp, Symbol.iterator); });
show("set desc tag", function () { return desc(sp, Symbol.toStringTag); });
var m = new Map([[1, 2]]), s = new Set([3]);
show("inst tag", function () { return m[Symbol.toStringTag] + " " + s[Symbol.toStringTag]; });
show("inst in", function () { return (Symbol.iterator in m) + " " + (Symbol.toStringTag in s) + " " + m.hasOwnProperty(Symbol.iterator) + " " + (Symbol.species in m); });
show("inst iter fn", function () { return typeof m[Symbol.iterator] + " " + (m[Symbol.iterator] === Map.prototype.entries); });
show("inst call iter", function () { var it = m[Symbol.iterator](); var r = it.next(); return r.value.join() + " " + r.done; });
show("string(m)", function () { return String(m) + " " + String(s) + " " + (m + "") ; });
show("string(m.keys())", function () { return String(m.keys()) + " " + String(s.values()) ; });
var mi = Object.getPrototypeOf(m.keys()), si = Object.getPrototypeOf(s.values());
show("miter syms", function () { var s = Object.getOwnPropertySymbols(mi); return s.length + " " + s[0].toString() + " " + desc(mi, Symbol.toStringTag) + " " + mi[Symbol.toStringTag]; });
show("siter tag", function () { return si[Symbol.toStringTag] + " " + desc(si, Symbol.toStringTag) + " " + (mi === si); });
var ip = Object.getPrototypeOf(mi);
show("iterproto", function () { return (ip === Object.getPrototypeOf(si)) + " " + Object.getOwnPropertySymbols(ip)[0].toString() + " " + desc(ip, Symbol.iterator) + " " + (ip === Object.prototype); });
show("iterproto call", function () { var it = m.keys(); return it[Symbol.iterator]() === it; });
show("iterproto fn id", function () { return mi[Symbol.iterator] === si[Symbol.iterator]; });
var ai = Object.getPrototypeOf([].keys());
show("array iterator", function () { return ai[Symbol.toStringTag] + " " + desc(ai, Symbol.toStringTag) + " " + (Object.getPrototypeOf(ai) === ip) + " " + Object.getOwnPropertyNames(ai).join(); });
show("array proto", function () { var p = Array.prototype; return (p[Symbol.iterator] === p.values) + " " + typeof p[Symbol.iterator] + " " + desc(p, Symbol.iterator) + " " + (Symbol.iterator in []) + " " + [][Symbol.iterator]().next().done; });
show("arr unscopables", function () { return typeof Array.prototype[Symbol.unscopables] + " " + desc(Array.prototype, Symbol.unscopables); });
show("tag literal", function () { var o = {[Symbol.toStringTag]: "Lit"}; return String(o); });
show("tag nonstring", function () { var o = {[Symbol.toStringTag]: 5}; return String(o); });
show("shadow map tag", function () { var x = new Map(); x[Symbol.toStringTag] = "X"; return String(x) + " " + x[Symbol.toStringTag] + " " + x.hasOwnProperty(Symbol.toStringTag); });
