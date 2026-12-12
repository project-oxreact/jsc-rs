function t(f) { try { return String(f()); } catch (x) { return x.name + ": " + x.message; } }
var a = Symbol("a"), b = Symbol("b"), c = Symbol("a");
// Collections keyed by and holding symbols.
var m = new Map([[a, 1], [b, 2]]); m.set(c, 3);
print(m.size, m.get(a), m.get(b), m.get(c), m.has(Symbol("a")), m.delete(b), m.size);
var st = new Set([a, a, c, b]); print(st.size, st.has(a), st.has(c), st.has(Symbol("a")));
for (var k of m.keys()) print(k.toString(), typeof k, k === a || k === c);
for (var v of st) print(v.description);
var mv = new Map(); mv.set("s", a); print(mv.get("s") === a, mv.get("s").description);
// Arrays holding symbols.
var arr = [a, b, 1, "x"]; print(arr.length, arr[0] === a, arr[1] === b, arr.indexOf(b), arr.indexOf(c), arr.includes(a), arr.includes(Symbol("a")), typeof arr[0]);
var copy = Array.from(arr); print(copy[1] === b, copy.length);
var sl = arr.slice(0, 2); print(sl[0] === a, sl[1].toString());
// Object.is, switch, ternary, equality.
print(Object.is(a, a), Object.is(a, c), Object.is(a, "a"));
switch (b) { case a: print("a"); break; case b: print("b"); break; default: print("none"); }
print(a == a, a == c, a != c, a === "Symbol(a)", "Symbol(a)" == a);
// Closures keep symbols.
function make(desc) { var s = Symbol(desc); return function () { return s; }; }
var f1 = make("closed"), f2 = make("closed");
print(f1() === f1(), f1() === f2(), f1().description);
// Symbol-keyed properties on objects held in closures survive collections.
function churn(n) { var junk; for (var i = 0; i < n; i++) { junk = {x: i, y: [i], s: Symbol("junk" + i)}; } return junk; }
var o = {}; var keep = Symbol("keep"); o[keep] = {v: "kept"}; o[Symbol("anon")] = 1; o[Symbol.for("reg")] = 2;
churn(30000);
var syms = Object.getOwnPropertySymbols(o);
print(syms.length, o[keep].v, syms[0] === keep, syms[1].description, syms[2].description, Symbol.keyFor(syms[2]), syms[2] === Symbol.for("reg"));
// A symbol only a key refers to.
var h = {}; h[Symbol("onlykey")] = "v"; churn(30000);
var hs = Object.getOwnPropertySymbols(h); print(hs.length, hs[0].description, h[hs[0]]);
// Registered symbols survive and stay identical across collections.
var r1 = Symbol.for("shared"); churn(30000); print(r1 === Symbol.for("shared"), Symbol.keyFor(r1));
// A symbol dropped and asked for again by key is a fresh equal one.
Symbol.for("dropped"); churn(30000); print(Symbol.for("dropped").description, Symbol.keyFor(Symbol.for("dropped")));
// Symbols as property values.
var pv = {s: a}; print(pv.s === a, pv.s.toString(), JSON.stringify(pv), JSON.stringify([a, {z: a}]));
// descriptors, defineProperty, assign, freeze, hasOwn, propertyIsEnumerable
var d = {}; Object.defineProperty(d, a, {value: 1, enumerable: true, writable: false, configurable: true});
var dd = Object.getOwnPropertyDescriptor(d, a); print(dd.value, dd.enumerable, dd.writable, dd.configurable);
d[a] = 2; print(d[a]); delete d[a]; print(a in d, d[a]);
var src = {[a]: "sa", [b]: "sb", n: 1}; Object.defineProperty(src, c, {value: "hidden", enumerable: false});
var dst = Object.assign({}, src); print(dst[a], dst[b], dst[c], dst.n, Object.getOwnPropertySymbols(dst).length, Object.getOwnPropertySymbols(src).length);
var descs = Object.getOwnPropertyDescriptors(src); print(Reflect.ownKeys(descs).length, descs[a].value, descs[c].enumerable);
print(src.hasOwnProperty(a), src.hasOwnProperty(c), src.propertyIsEnumerable(a), src.propertyIsEnumerable(c), Object.hasOwn(src, b));
var fr = Object.freeze({[a]: 1}); fr[a] = 2; print(fr[a], Object.isFrozen(fr));
print(Reflect.has(src, a), Reflect.get(src, a), Reflect.set(src, a, "new"), src[a], Reflect.deleteProperty(src, a), a in src);
print(Reflect.defineProperty(src, b, {value: "def"}), src[b]);
var ro = {}; Object.defineProperty(ro, a, {value: 1}); print(t(function () { "use strict"; ro[a] = 2; }), ro[a]);
// Symbols in Object.entries/keys/values/for-in ignore symbol keys.
var e = {[a]: 1, k: 2}; print(Object.keys(e).join(), Object.values(e).join(), Object.entries(e).join(), Object.getOwnPropertyNames(e).join());
for (var key in e) print("in", key);
// Errors.
print(t(function () { return a + 1; }), t(function () { return a + ""; }), t(function () { return `${a}`; }), t(function () { return a * 1; }), t(function () { return a < 1; }));
print(t(function () { return "x".indexOf(a); }), t(function () { return "x".repeat(a); }), t(function () { return Math.abs(a); }), t(function () { return parseInt(a); }), t(function () { return Number(a); }));
print(t(function () { return [a].join(); }), t(function () { return [1, 2].join(a); }), t(function () { return new Set([1]).add(a).size; }), t(function () { return a.foo; }));
print(t(function () { return Symbol(a); }), t(function () { return Symbol.for(a); }), t(function () { return Symbol.keyFor(1); }), t(function () { return new Symbol("x"); }), t(function () { return a.toString(); }), t(function () { return a.valueOf() === a; }));
print(String(a), String(Symbol()), a.toString(), Symbol("x y").description, [].concat(a).length);
print(t(function () { return [b, a].sort(); }), t(function () { return JSON.parse(a); }), t(function () { return new RegExp(a); }), t(function () { return /x/.test(a); }), t(function () { return [a].indexOf(a); }));
var cr = Object.create({[b]: "inherited"}, {[a]: {value: "own", enumerable: true}}); print(cr[a], cr[b], a in cr, b in cr, Object.getOwnPropertySymbols(cr).length, cr.hasOwnProperty(b));
var dp = Object.defineProperties({}, {[a]: {value: 1, enumerable: true}, n: {value: 2}}); print(dp[a], dp.n, Reflect.ownKeys(dp).length);
var many = {}; var made = []; for (var i = 0; i < 300; i++) { var sy = Symbol("s" + i); many[sy] = i; made.push(sy); }
var sum = 0; for (var i = 0; i < made.length; i++) sum += many[made[i]]; print(sum, Object.getOwnPropertySymbols(many).length, Object.getOwnPropertySymbols(many)[299].description);
for (var i = 0; i < 300; i += 2) delete many[made[i]]; print(Object.getOwnPropertySymbols(many).length, many[made[1]], many[made[2]]);
// Arrays, maps and sets take symbol-keyed properties without changing what they hold.
var tag = Symbol("tag");
var arr2 = [1, 2]; arr2[tag] = "tagged";
print(arr2.length, arr2[tag], Object.getOwnPropertySymbols(arr2).length, Reflect.ownKeys(arr2).length, JSON.stringify(arr2), arr2.join());
var map2 = new Map([[1, 2]]); map2[tag] = "on map"; var set2 = new Set([1]); set2[tag] = "on set";
print(map2.size, map2[tag], set2.size, set2[tag], Object.getOwnPropertySymbols(map2).length, Object.getOwnPropertySymbols(set2.values()).length, Reflect.ownKeys(set2).length);
var it = map2.keys(); it[tag] = 1; print(it[tag], it.next().value, Object.getOwnPropertySymbols(it).length);
