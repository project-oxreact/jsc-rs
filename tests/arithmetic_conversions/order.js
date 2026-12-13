function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }
function logged(f) { log = []; var r = f(); return r + " [" + log.join(",") + "]"; }
function all(a, b) { return [a - b, a * b, a / b, a % b, a ** b].join(); }
show("operands then hooks", function () { log = []; var a = {valueOf: rec("conv-a", 6)}; function g() { log.push("eval-b"); return {valueOf: rec("conv-b", 3)}; } var r = a - g(); return r + " " + log.join(); });
show("left first for -", function () { return logged(function () { return {valueOf: rec("l", 1)} - {valueOf: rec("r", 2)}; }); });
show("left first for *", function () { return logged(function () { return {valueOf: rec("l", 1)} * {valueOf: rec("r", 2)}; }); });
show("left first for /", function () { return logged(function () { return {valueOf: rec("l", 1)} / {valueOf: rec("r", 2)}; }); });
show("left first for %", function () { return logged(function () { return {valueOf: rec("l", 1)} % {valueOf: rec("r", 2)}; }); });
show("left first for **", function () { return logged(function () { return {valueOf: rec("l", 1)} ** {valueOf: rec("r", 2)}; }); });
show("object and primitive", function () { return logged(function () { return all({valueOf: rec("v", 6)}, 4); }); });
show("primitive and object", function () { return logged(function () { return all(6, {valueOf: rec("v", 4)}); }); });
show("valueOf before toString", function () { return logged(function () { return {valueOf: rec("v", 8), toString: rec("t", "9")} - 2; }); });
show("object result moves on", function () { return logged(function () { return {valueOf: rec("v", {}), toString: rec("t", "9")} * 2; }); });
show("toString only", function () { return all({toString: function () { return "7"; }}, 2); });
show("same object twice", function () { return logged(function () { var a = {valueOf: rec("a", 3)}; return all(a, a); }); });
show("number hint", function () { var h = []; var o = {[Symbol.toPrimitive]: function (x) { h.push(x); return 4; }}; var r = [o - 1, o * 1, o / 1, o % 3, o ** 1, 1 - o]; return r.join() + " " + h.join(); });
show("toPrimitive both sides", function () { var h = []; var a = {[Symbol.toPrimitive]: function (x) { h.push("a" + x); return 6; }}, b = {[Symbol.toPrimitive]: function (x) { h.push("b" + x); return 2; }}; var r = a / b; return r + " " + h.join(); });
show("toPrimitive returns object", function () { return {[Symbol.toPrimitive]: function () { return {}; }} - 1; });
show("toPrimitive not callable", function () { return {[Symbol.toPrimitive]: 1} * 1; });
show("none callable", function () { return {valueOf: 1, toString: 2} / 1; });
show("null prototype", function () { return Object.create(null) % 1; });
show("getter order", function () { log = []; var a = {get valueOf() { log.push("get-a"); return function () { return 1; }; }}, b = {get valueOf() { log.push("get-b"); return function () { return 2; }; }}; var r = a ** b; return r + " " + log.join(); });
show("hook runs once", function () { var n = 0, o = {valueOf: function () { n++; return 2; }}; var r = (o - 1) + "," + (o * 2) + "," + (8 / o); return r + " " + n; });
show("strings from hooks", function () { return all({valueOf: function () { return "12"; }}, {valueOf: function () { return "4"; }}) + " " + all({valueOf: function () { return " 0x10 "; }}, "2"); });
show("object text is NaN", function () { return all({}, 1) + " " + all(1, {}) + " " + all({}, {}); });
show("undefined and null from hooks", function () { var u = {valueOf: function () { return undefined; }}, n = {valueOf: function () { return null; }}; return all(u, 1) + " " + all(n, 2) + " " + all(2, n); });
show("boolean from hook", function () { var t = {valueOf: function () { return true; }}; return all(t, 2) + " " + all(5, t); });
show("negative zero", function () { var z = {valueOf: function () { return -0; }}; return [Object.is(z * 1, -0), Object.is(z - 0, -0), Object.is(1 / z, -Infinity), Object.is(z % 1, -0), Object.is(z ** 1, -0), Object.is(5 % z, NaN)].join(); });
show("infinity and zero", function () { var i = {valueOf: function () { return Infinity; }}, z = {valueOf: function () { return 0; }}; return all(i, 2) + " " + all(1, z) + " " + all(i, i) + " " + all(z, z); });
show("remainder signs", function () { var a = {valueOf: function () { return -7; }}; return [a % 3, 7 % {valueOf: function () { return -3; }}, a % {valueOf: function () { return 2.5; }}].join(); });
show("exponent edge cases", function () { var o = function (v) { return {valueOf: function () { return v; }}; }; return [o(1) ** Infinity, o(-1) ** Infinity, o(2) ** -1, o(0) ** 0, o(NaN) ** 0, 1 ** o(NaN), o(-8) ** (1 / 3)].join(); });
show("large and small", function () { var big = {valueOf: function () { return 1e308; }}; return [big * 10, (0 - big) * 10, big / 1e-10, 5e-324 / {valueOf: function () { return 2; }}].join(); });
show("hook throws", function () { return {valueOf: function () { throw new RangeError("boom"); }} - 1; });
show("hook throws on the right", function () { return 1 * {valueOf: function () { throw new RangeError("boom"); }}; });
show("left throws first", function () { log = []; try { ({valueOf: function () { log.push("l"); throw new Error("L"); }}) / ({valueOf: function () { log.push("r"); throw new Error("R"); }}); } catch (e) { return e.message + " " + log.join(); } });
show("left runs before right throws", function () { log = []; try { ({valueOf: rec("l", 1)}) % ({valueOf: function () { log.push("r"); throw new Error("R"); }}); } catch (e) { return e.message + " " + log.join(); } });
show("exception caught in the caller", function () { function f(o) { try { return o ** 2; } catch (e) { return "caught " + e.message; } } return f({valueOf: function () { throw new Error("in hook"); }}); });
show("hooks nest", function () { var inner = {valueOf: function () { return 2; }}; var outer = {valueOf: function () { return inner * 3 - 5; }}; return outer + 1; });
show("recursion", function () { var depth = 0; var o = {valueOf: function () { return depth++ < 20 ? o - 0 : 3; }}; return o * 2; });
show("compound assignment", function () { var x = {valueOf: function () { return 5; }}; x -= 2; var y = {valueOf: function () { return 5; }}; y *= 2; var z = {valueOf: function () { return 5; }}; z /= 2; var w = {valueOf: function () { return 5; }}; w %= 3; var v = {valueOf: function () { return 2; }}; v **= 5; return [x, y, z, w, v].join(); });
show("compound on members", function () { var o = {a: {valueOf: function () { return 9; }}}; o.a -= 4; var arr = [{valueOf: function () { return 9; }}]; arr[0] %= 4; return o.a + " " + arr[0]; });
show("in a loop", function () { var n = 0, o = {valueOf: function () { n++; return 2; }}, s = 0; for (var i = 0; i < 40; i++) { s += o * 3 - o; } return s + " " + n; });
show("parameters", function () { function sub(a, b) { return a - b; } return sub(5, 2) + " " + sub("9", {toString: function () { return "4"; }}) + " " + sub({valueOf: function () { return 1; }}, 3); });
show("generator", function () { function* g() { var x = yield 1; return x * 4; } var it = g(); it.next(); return it.next({valueOf: function () { return 9; }}).value; });
show("class field", function () { class A { f = {valueOf: function () { return 6; }} ** 2; } return new A().f; });
show("bitwise operators are not covered but agree on numbers", function () { return [6 & 3, 6 | 3, 6 ^ 3, 1 << 3, -16 >> 2, -1 >>> 28].join(); });
