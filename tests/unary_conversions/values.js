function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
function big(v) { return {valueOf: function () { return v; }}; }
function mixed(f) { try { return f(); } catch (e) { return e.name + ": " + e.message; } }
function all(a) { var x = a, y = a, z = a, w = a; return [+a, -a, x++, ++y, z--, --w].join(); }
show("number wrappers", function () { return all(new Number(5)) + " " + (-new Number(0)) + " " + Object.is(-new Number(0), -0); });
show("string wrappers", function () { return all(new String("12")) + " " + all(new String("a")); });
show("boolean wrappers", function () { return all(new Boolean(true)) + " " + all(new Boolean(false)); });
show("wrapper valueOf replaced", function () { var n = new Number(1); n.valueOf = function () { return 9; }; return all(n); });
show("wrapper toString replaced", function () { var s = new String("a"); s.valueOf = null; s.toString = function () { return "8"; }; return all(s); });
show("prototype valueOf replaced", function () { Number.prototype.valueOf = function () { return 42; }; return all(new Number(1)); });
show("bigint hooks", function () { return [-big(6n), -big(-6n), -big(0n), mixed(function () { return +big(6n); })].join(); });
show("bigint update", function () { var a = big(6n), b = big(6n), c = big(6n), d = big(6n); var r = [a++, ++b, c--, --d]; return r.join() + " " + [a, b, c, d].join() + " " + typeof a; });
show("bigint update big", function () { var a = big(2n ** 70n), b = big(-(2n ** 70n)); a++; b--; return [a, b].join(); });
show("bigint wrappers", function () { var a = Object(5n), b = Object(5n); var r = a++; var s = --b; return [-Object(5n), r, a, s, b, typeof a, typeof r].join() + " " + mixed(function () { return +Object(5n); }); });
show("bigint from toPrimitive", function () { var o = {[Symbol.toPrimitive]: function (h) { return h == "number" ? 5n : 0n; }}; var p = {[Symbol.toPrimitive]: function (h) { return h == "number" ? 5n : 0n; }}; return [-o, p++, p].join(); });
show("unary plus of bigint", function () { return [mixed(function () { return +big(1n); }), mixed(function () { return +1n; }), mixed(function () { return +Object(1n); }), mixed(function () { return +big("1n"); })].join(" | "); });
show("bigint negation of primitives", function () { return [-1n, -(-1n), -0n, - -5n].join(); });
show("symbol operand", function () { return mixed(function () { return -Symbol(); }) + " | " + mixed(function () { return +Symbol(); }) + " | " + mixed(function () { var s = Symbol(); s++; return s; }) + " | " + mixed(function () { var s = Symbol(); return --s; }); });
show("symbol from hook", function () { var s = Symbol(); return [mixed(function () { return -{valueOf: function () { return s; }}; }), mixed(function () { return +{valueOf: function () { return s; }}; }), mixed(function () { var o = {valueOf: function () { return s; }}; o++; return o; }), mixed(function () { var o = {valueOf: function () { return s; }}; return --o; })].join(" | "); });
show("symbol wrapper", function () { return mixed(function () { return -Object(Symbol("a")); }) + " | " + mixed(function () { var o = Object(Symbol("a")); o++; return o; }); });
show("failed update keeps the symbol", function () { var s = Symbol("k"); try { s++; } catch (e) { return typeof s + " " + s.toString(); } });
show("array", function () { return all([5]) + " " + all([]) + " " + all([[3]]) + " " + all([1, 2]) + " " + all(["8"]); });
show("array element hook", function () { return all([{toString: function () { return "9"; }}]); });
show("array join replaced", function () { var a = [1]; a.join = function () { return "6"; }; return all(a); });
show("typed array", function () { return all(new Uint8Array([6])) + " " + all(new Uint8Array([6, 1])) + " " + all(new Uint8Array(0)); });
show("plain objects", function () { return all({}) + " " + all({a: 1}); });
show("function", function () { return all(function () {}) + " " + all(Math.abs); });
show("error", function () { return all(new Error("m")) + " " + all(new RangeError("3")); });
show("map and set", function () { return all(new Map()) + " " + all(new Set()); });
show("regexp", function () { return all(/a/g); });
show("date", function () { return all(new Date(10)) + " " + (new Date(10).getTime() == +new Date(10)); });
show("date hook replaced", function () { var d = new Date(0); d.valueOf = function () { return 100; }; return all(d); });
show("date toPrimitive replaced", function () { var d = new Date(0); d[Symbol.toPrimitive] = function (h) { return h == "number" ? 12 : 2; }; return all(d); });
show("global", function () { return all(globalThis); });
show("wasm globals", function () { var g = new WebAssembly.Global({value: "i32", mutable: true}, 5); var h = new WebAssembly.Global({value: "i64"}, 7n); return [-g, +g, -h, mixed(function () { return +h; })].join(); });
show("primitive results", function () { return [+"5", +" 6 ", +"x", -"5", -"", +null, +undefined, +true, -null, -undefined, +[], -[], +"0x10", +"1e3"].join(); });
show("primitive updates", function () { var a = "5", b = "x", c = null, d = undefined, e = true, f = 5n, g = 1.5, h = "0x10"; a++; b++; c++; d++; e++; f++; g++; h++; return [a, b, c, d, e, f, g, h].join(); });
show("primitive postfix values", function () { var a = "5", b = null, c = undefined, d = true, e = "x"; return [a++, b++, c++, d++, e++, typeof a++].join(); });
show("negation edge cases", function () { return [-0, Object.is(-0, -0), -(-0), -NaN, -Infinity, -(2 ** 31), -(-(2 ** 31)), -2147483648, -(0), Object.is(-"0", -0)].join(); });
show("parameters in a hot loop", function () { function neg(a) { return -a; } function inc(a) { return a++ + 1; } var c = 0; for (var i = 0; i < 300; i++) { c += neg(i) + inc(i); } return c + " " + neg(big(4)) + " " + inc(big(4)); });
show("number loop", function () { var n = 0; for (var i = 1; i < 1000; i++) { n += -i + +i + (i++ - --i) + (i-- , ++i); } return n; });
show("counters", function () { var a = 0; for (var i = 0; i < 100; i++) { a++; --a; ++a; } var b = 1.5; b++; var c = -1; c--; var d = 2147483647; d++; return [a, b, c, d].join(); });
show("gc inside the hook", function () { var o = {valueOf: function () { fullGC(); edenGC(); for (var i = 0; i < 50; i++) { [i, {i: i}, "s" + i]; } fullGC(); return 2n ** 80n; }}; var p = {valueOf: o.valueOf}; var q = {valueOf: o.valueOf}; var r = p++; return [-o, r, p, --q].join(); });
show("gc inside the hook of a member", function () { var h = {a: {valueOf: function () { fullGC(); edenGC(); return 7; }}}; var r = h.a++; return [r, h.a].join(); });
show("gc with live operands", function () { var objs = []; for (var i = 0; i < 20; i++) { objs.push({valueOf: function () { edenGC(); return i; }}); } var s = 0; for (var i = 0; i < 20; i++) { s += -objs[i] + +objs[19 - i]; } for (var i = 0; i < 20; i++) { objs[i]++; s += objs[i]; } return s; });
