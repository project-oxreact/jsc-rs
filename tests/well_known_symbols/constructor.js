// `Symbol` as a value: its properties, their descriptors, writes and deletes in
// sloppy and strict code, aliases and shadowing.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
function d(o, k) { var x = Object.getOwnPropertyDescriptor(o, k); return x === undefined ? "none" : [typeof x.value, x.writable, x.enumerable, x.configurable].join("/"); }
show("typeof", function () { return typeof Symbol + " " + (typeof Symbol.iterator) + " " + typeof Symbol.for + " " + typeof Symbol.keyFor; });
show("desc iterator", function () { return d(Symbol, "iterator") + " " + d(Symbol, "toStringTag") + " " + d(Symbol, "asyncDispose"); });
show("desc for", function () { return d(Symbol, "for") + " " + d(Symbol, "keyFor"); });
show("alias", function () { var S = Symbol; return S.iterator === Symbol.iterator; });
show("alias for", function () { var S = Symbol; return S.for("k") === Symbol.for("k"); });
show("alias call", function () { var S = Symbol; return typeof S("x") + " " + S("x").toString(); });
show("alias keyFor", function () { var f = Symbol.keyFor; return f(Symbol.for("q")); });
show("alias for fn", function () { var f = Symbol["for"]; return f("z") === Symbol.for("z"); });
show("dynamic key", function () { var k = "iterator"; return Symbol[k] === Symbol.iterator; });
show("assign sloppy", function () { Symbol.iterator = 1; return typeof Symbol.iterator; });
show("assign strict", function () { "use strict"; Symbol.iterator = 1; return typeof Symbol.iterator; });
show("delete sloppy", function () { return delete Symbol.iterator; });
show("delete strict", function () { "use strict"; return delete Symbol.iterator; });
show("define", function () { Object.defineProperty(Symbol, "iterator", {value: 1}); return 1; });
show("define new", function () { Object.defineProperty(Symbol, "custom", {value: 7}); return Symbol.custom; });
show("expando", function () { Symbol.extra = 3; return Symbol.extra + " " + d(Symbol, "extra"); });
show("in", function () { return ("iterator" in Symbol) + " " + ("nope" in Symbol); });
show("frozen", function () { return Object.isFrozen(Symbol) + " " + Object.isExtensible(Symbol); });
show("symbols of", function () { return Object.getOwnPropertySymbols(Symbol).length; });
show("shadow param", function () { return (function (Symbol) { return Symbol.iterator; })({iterator: "mine"}); });
show("shadow var", function () { var Symbol = {iterator: "v"}; return Symbol.iterator + Symbol["iterator"]; });
show("shadow let block", function () { { let Symbol = {iterator: 2}; return Symbol.iterator; } });
show("shadow func", function () { function Symbol() { return 1; } return typeof Symbol.iterator + " " + Symbol(); });
show("shadow obj key", function () { var o = {Symbol: {iterator: "k"}}; return o.Symbol.iterator; });
show("new Symbol", function () { return new Symbol(); });
show("instanceof", function () { return Symbol() instanceof Symbol; });
