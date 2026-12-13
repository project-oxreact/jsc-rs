// Symbol.prototype as an object: what it inherits, what it holds, and how the
// members are attributed and called.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
function d(o, k) { var x = Object.getOwnPropertyDescriptor(o, k); if (x === undefined) return "none"; return [typeof x.value, x.writable, x.enumerable, x.configurable].join("/"); }
var P = Symbol.prototype, s = Symbol("d");
show("typeof", function () { return typeof P + " " + (Object.getPrototypeOf(P) === Object.prototype) + " " + (P.constructor === Symbol) + " " + (Object.getPrototypeOf(Symbol()) === P); });
show("Symbol.prototype", function () { return d(Symbol, "prototype") + " " + (Object.getOwnPropertyDescriptor(Symbol, "prototype").value === P); });
show("names", function () { return Object.getOwnPropertyNames(P).join(); });
show("symbols", function () { return Object.getOwnPropertySymbols(P).map(function (x) { return x.toString(); }).join(); });
show("constructor", function () { return d(P, "constructor"); });
show("methods", function () { return d(P, "toString") + " " + d(P, "valueOf"); });
show("tag", function () { return d(P, Symbol.toStringTag) + " " + P[Symbol.toStringTag]; });
show("toPrimitive", function () { return d(P, Symbol.toPrimitive) + " " + typeof P[Symbol.toPrimitive]; });
show("not enumerable", function () { return Object.keys(P).length + " " + JSON.stringify(P); });
show("symbol methods", function () { return s.toString() + " " + (s.valueOf() === s) + " " + s.description + " " + (s[Symbol.toPrimitive]() === s) + " " + (s[Symbol.toPrimitive]("number") === s); });
show("call", function () { return P.toString.call(s) + " " + (P.valueOf.call(s) === s) + " " + (P[Symbol.toPrimitive].call(s) === s); });
show("call with a wrapper", function () { var w = Object(s); return P.toString.call(w) + " " + (P.valueOf.call(w) === s) + " " + (P[Symbol.toPrimitive].call(w) === s); });
show("toString receiver", function () { return P.toString.call({}); });
show("valueOf receiver", function () { return P.valueOf.call(1); });
show("toPrimitive receiver", function () { return P[Symbol.toPrimitive].call("x"); });
show("toString on null", function () { return P.toString.call(null); });
show("description of the prototype", function () { return P.description; });
show("toString of the prototype", function () { return P.toString(); });
show("valueOf of the prototype", function () { return P.valueOf(); });
show("string of the prototype", function () { return String(P); });
show("description of an inheritor", function () { return Object.create(Object(s)).description; });
show("toString of an inheritor", function () { return Object.create(Object(s)).toString(); });
show("valueOf of an inheritor", function () { return Object.create(Object(s)).valueOf(); });
show("descriptions", function () { return Symbol().description + " " + Symbol("").description.length + " " + Symbol("a b").description + " " + Symbol.iterator.description + " " + Symbol.for("k").description; });
show("tostring", function () { return Symbol().toString() + Symbol("").toString() + String(Symbol("x")) + Symbol.iterator.toString(); });
show("own members of a symbol", function () { return s.hasOwnProperty("description") + " " + s.hasOwnProperty("toString") + " " + ("description" in Object(s)); });
show("members as values", function () { return s.foo + " " + typeof s.toString + " " + typeof s.valueOf + " " + typeof s.constructor + " " + (s.constructor === Symbol); });
show("proto of a symbol", function () { return (s.__proto__ === P) + " " + (Object.getPrototypeOf(s) === P) + " " + (Object.getPrototypeOf(Object(s)) === P); });
show("symbol is not an instance", function () { return (s instanceof Symbol) + " " + (Object(s) instanceof Symbol) + " " + (Object.create(P) instanceof Symbol); });
show("new Symbol", function () { return new Symbol(); });
show("keyFor wrapper", function () { return Symbol.keyFor(Object(Symbol.for("a"))); });
