// The Symbol.iterator getter on Symbol.prototype is found through a symbol
// primitive with the primitive as receiver. Array.from and Uint8Array.from
// ask for it first and fall back to the indexed path when it is null.
function show(label, f) { try { print(label + ": " + f()); } catch (e) { print(label + ": " + e.name + "|" + e.message); } }
var P = Symbol.prototype, key = Symbol.iterator, seen = "", calls = 0;
function install(get) { Object.defineProperty(P, key, { configurable: true, get: get }); }
install(function () { "use strict"; seen = typeof this; calls++; return null; });
show("strict symbol", function () { var s = Symbol("s"); calls = 0; return String(s[key]) + "|" + seen + "|" + calls; });
show("strict wrapper", function () { var w = Object(Symbol("s")); calls = 0; return String(w[key]) + "|" + seen + "|" + calls; });
show("strict prototype", function () { calls = 0; return String(P[key]) + "|" + seen + "|" + calls; });
show("array strict", function () { calls = 0; var r = Array.from(Symbol("s")); return r.length + "|" + seen + "|" + calls; });
show("typed strict", function () { calls = 0; var r = Uint8Array.from(Symbol("s")); return r.length + "|" + seen + "|" + calls; });
install(function () { seen = typeof this; calls++; return null; });
show("sloppy symbol", function () { var s = Symbol("s"); calls = 0; return String(s[key]) + "|" + seen + "|" + calls; });
show("sloppy wrapper", function () { var w = Object(Symbol("s")); calls = 0; return String(w[key]) + "|" + seen + "|" + calls; });
show("sloppy prototype", function () { calls = 0; return String(P[key]) + "|" + seen + "|" + calls; });
show("array sloppy", function () { calls = 0; var r = Array.from(Symbol("s")); return r.length + "|" + seen + "|" + calls; });
show("typed sloppy", function () { calls = 0; var r = Uint8Array.from(Symbol("s")); return r.length + "|" + seen + "|" + calls; });
show("string primitive", function () { return typeof "x"[key]; });
show("number primitive", function () { return String((1)[key]); });
show("boolean primitive", function () { return String(true[key]); });
delete P[key];
show("deleted", function () { return String(Symbol("s")[key]); });
