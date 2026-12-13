// A wrapper converts through Symbol.prototype[Symbol.toPrimitive], which gives
// its symbol, so every conversion that rejects a symbol rejects a wrapper too.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var s = Symbol("d");
function w() { return Object(s); }
show("string", function () { return String(w()); });
show("template", function () { return `${w()}`; });
show("concat", function () { return "a" + w(); });
show("concat method", function () { return "a".concat(w()); });
show("plus", function () { return +w(); });
show("negate", function () { return -w(); });
show("plus one", function () { return w() + 1; });
show("plus object", function () { return w() + {}; });
show("plus symbol", function () { return s + w(); });
show("plus wrapper", function () { return w() + w(); });
show("multiply", function () { return w() * 2; });
show("number", function () { return Number(w()); });
show("less", function () { return w() < 1; });
show("less string", function () { return w() < "a"; });
show("less wrapper", function () { return w() < w(); });
show("math", function () { return Math.abs(w()); });
show("isNaN", function () { return isNaN(w()); });
show("parseInt", function () { return parseInt(w()); });
show("join", function () { return [w()].join(); });
show("join separator", function () { return [1, 2].join(w()); });
show("bigint", function () { return BigInt(w()); });
show("bigint compare", function () { return 1n == w(); });
show("bigint less", function () { return 1n < w(); });
show("bigint add", function () { return 1n + w(); });
show("increment", function () { var x = w(); x++; return x; });
show("switch", function () { var x = w(); switch (x) { case x: return "same"; default: return "other"; } });
show("symbol string", function () { return String(s) + " " + s.toString() + " " + s.description; });
show("plain string", function () { return String({}) + " " + String([1, 2]) + " " + String(null); });
show("plain number", function () { return +{} + " " + (({}) == 1) + " " + (+"3" + +true); });
