function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }
function logged(f) { log = []; var r = f(); return r + " [" + log.join(",") + "]"; }
function obj(v) { return {valueOf: function () { return v; }}; }
show("plus calls the hook once", function () { return logged(function () { return +{valueOf: rec("v", 5)}; }); });
show("minus calls the hook once", function () { return logged(function () { return -{valueOf: rec("v", 5)}; }); });
show("prefix increment once", function () { return logged(function () { var x = {valueOf: rec("v", 5)}; var r = ++x; return r + "," + x; }); });
show("postfix increment once", function () { return logged(function () { var x = {valueOf: rec("v", 5)}; var r = x++; return r + "," + x; }); });
show("prefix decrement once", function () { return logged(function () { var x = {valueOf: rec("v", 5)}; var r = --x; return r + "," + x; }); });
show("postfix decrement once", function () { return logged(function () { var x = {valueOf: rec("v", 5)}; var r = x--; return r + "," + x; }); });
show("valueOf before toString", function () { return logged(function () { var o = {valueOf: rec("v", 8), toString: rec("t", "9")}; return [+o, -o, o++, o].join(); }); });
show("object result moves on", function () { return logged(function () { var o = {valueOf: rec("v", {}), toString: rec("t", "9")}; return [+o, -o].join(); }); });
show("toString only", function () { var o = {toString: function () { return "7"; }}; return [+o, -o, ++o].join(); });
show("number hint", function () { var h = []; var o = {[Symbol.toPrimitive]: function (x) { h.push(x); return 4; }}; var a = +o, b = -o, c = o++; var d = {[Symbol.toPrimitive]: function (x) { h.push(x); return 4; }}; var e = --d; return [a, b, c, e].join() + " " + h.join(); });
show("toPrimitive returns object", function () { return -{[Symbol.toPrimitive]: function () { return {}; }}; });
show("toPrimitive returns object for update", function () { var o = {[Symbol.toPrimitive]: function () { return {}; }}; o++; return o; });
show("toPrimitive not callable", function () { return -{[Symbol.toPrimitive]: 1}; });
show("none callable", function () { var o = {valueOf: 1, toString: 2}; return o--; });
show("null prototype", function () { return -Object.create(null); });
show("getter order", function () { log = []; var o = {get valueOf() { log.push("get"); return function () { return 3; }; }}; var r = -o; return r + " " + log.join(); });
show("strings from hooks", function () { return [+obj("12"), -obj("12"), -obj(" 0x10 "), -obj(""), +obj("1e3"), -obj("abc")].join(); });
show("object text is NaN", function () { var o = {}; return [+{}, -{}, -[], -[5], -[1, 2], +[], +[[7]]].join(); });
show("undefined and null from hooks", function () { var u = obj(undefined), n = obj(null); return [+u, -u, +n, Object.is(-n, -0)].join(); });
show("boolean from hook", function () { return [+obj(true), -obj(true), -obj(false)].join(); });
show("negative zero", function () { return [Object.is(-obj(0), -0), Object.is(-obj(-0), 0), Object.is(+obj(-0), -0), Object.is(-obj(NaN), NaN)].join(); });
show("update of negative zero", function () { var x = obj(-0); var old = x++; return [Object.is(old, -0), x].join(); });
show("doubles", function () { return [-obj(1.5), -obj(Infinity), +obj(-Infinity), -obj(1e308), -obj(5e-324)].join(); });
show("update arithmetic", function () { var a = obj(1.5), b = obj(-1), c = obj(2 ** 53), d = obj(Infinity), e = obj(NaN); a++; b--; c++; d--; e++; return [a, b, c, d, e].join(); });
show("update of an int boundary", function () { var a = obj(2147483647), b = obj(-2147483648); a++; b--; return [a, b].join(); });
show("hook throws", function () { return -{valueOf: function () { throw new RangeError("boom"); }}; });
show("hook throws for plus", function () { return +{valueOf: function () { throw new RangeError("boom"); }}; });
show("hook throws for increment", function () { var x = {valueOf: function () { throw new RangeError("boom"); }}; x++; return "unreached"; });
show("failed update keeps the value", function () { var x = {valueOf: function () { throw new RangeError("boom"); }}; try { ++x; } catch (e) { } return typeof x + " " + (x.valueOf === undefined); });
show("exception caught in the caller", function () { function f(o) { try { return -o; } catch (e) { return "caught " + e.message; } } return f({valueOf: function () { throw new Error("in hook"); }}); });
show("hooks nest", function () { var inner = obj(2); var outer = {valueOf: function () { return -inner + 10; }}; return -outer; });
show("recursion", function () { var depth = 0; var o = {valueOf: function () { return depth++ < 20 ? -o : 3; }}; return -o; });
show("negation of negation", function () { return [- -obj(4), -(-obj(4)), +-obj(4), -+obj(4), - - -obj(1)].join(); });
show("update in an expression", function () { var x = obj(5); var y = x++ + x++; var z = obj(5); var w = ++z + z++; return [y, x, w, z].join(); });
show("update order with the right side", function () { log = []; var x = {valueOf: rec("x", 1)}; var r = x++ + (log.push("rhs"), 10); return r + " " + log.join(); });
show("in a loop", function () { var n = 0, o = {valueOf: function () { n++; return 2; }}, s = 0; for (var i = 0; i < 40; i++) { s += -o + +o; } return s + " " + n; });
show("counting loop of hooks", function () { var c = {n: 0, valueOf: function () { return this.n; }}; var s = 0; for (var i = 0; i < 20; i++) { var o = {valueOf: function () { return i; }}; o++; s += o; } return s; });
show("parameters", function () { function neg(a) { return -a; } function inc(a) { return a++; } function pre(a) { return ++a; } return [neg(5), neg("3"), neg(obj(7)), inc(obj(7)), pre(obj(7)), inc("5"), pre("5"), pre(null), pre(undefined), inc(true)].join(); });
show("generator", function () { function* g() { var x = yield 1; x++; return x; } var it = g(); it.next(); return it.next(obj(9)).value; });
show("class field", function () { class A { f = -obj(6); g = +obj(6); } var a = new A(); return a.f + " " + a.g; });
show("typeof of results", function () { return [typeof +obj(1), typeof -obj(1), typeof (obj(1) + 0), (function () { var x = obj(1); x++; return typeof x; })()].join(); });
