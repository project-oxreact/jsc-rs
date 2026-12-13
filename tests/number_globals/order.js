function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }
function logged(f) { log = []; var r = f(); return r + " [" + log.join(",") + "]"; }
function obj(v) { return {valueOf: function () { return v; }}; }
function str(v) { return {toString: function () { return v; }}; }
show("parseInt string first", function () { return logged(function () { return parseInt({toString: rec("s", "12"), valueOf: rec("sv", 5)}, {valueOf: rec("r", 10)}); }); });
show("parseInt uses string hint", function () { return logged(function () { return parseInt({valueOf: rec("v", "7"), toString: rec("t", "9")}); }); });
show("parseInt radix after string", function () { return logged(function () { return parseInt({toString: rec("s", "ff")}, {valueOf: rec("r", 16)}); }); });
show("parseInt radix not converted when string throws", function () { log = []; try { parseInt({toString: function () { log.push("s"); throw new Error("S"); }}, {valueOf: rec("r", 10)}); } catch (e) { return e.message + " " + log.join(); } });
show("parseInt radix throws", function () { log = []; try { parseInt({toString: rec("s", "1")}, {valueOf: function () { log.push("r"); throw new Error("R"); }}); } catch (e) { return e.message + " " + log.join(); } });
show("parseInt radix is toNumber", function () { return [parseInt("11", obj(2)), parseInt("11", "2"), parseInt("11", {toString: function () { return "3"; }}), parseInt("11", null), parseInt("11", undefined), parseInt("11", true), parseInt("11", NaN), parseInt("11", 2.9), parseInt("11", -2), parseInt("11", 0), parseInt("11", 1), parseInt("11", 37), parseInt("11", 36)].join(); });
show("parseInt radix int32 wrap", function () { return [parseInt("11", 4294967298), parseInt("11", 4294967296), parseInt("11", 2 ** 32 + 16), parseInt("11", -4294967294), parseInt("11", Infinity), parseInt("11", -Infinity), parseInt("11", 1e20)].join(); });
show("parseInt radix once", function () { var n = 0; parseInt("1", {valueOf: function () { n++; return 10; }}); return n; });
show("parseInt radix not converted for a bad string? still converted", function () { log = []; parseInt("", {valueOf: rec("r", 10)}); parseInt(undefined, {valueOf: rec("r2", 10)}); return log.join(); });
show("parseInt radix bigint", function () { return parseInt("11", 2n); });
show("parseInt radix symbol", function () { return parseInt("11", Symbol()); });
show("parseInt string symbol", function () { return parseInt(Symbol()); });
show("parseInt string bigint", function () { return [parseInt(12n), parseInt(-5n, 10), parseInt(2n ** 70n), parseInt(Object(7n))].join(); });
show("parseInt hook throws", function () { return parseInt({toString: function () { throw new RangeError("boom"); }}); });
show("parseInt hook returns object", function () { return parseInt({toString: function () { return {}; }, valueOf: function () { return {}; }}); });
show("parseInt toPrimitive", function () { var h = []; var o = {[Symbol.toPrimitive]: function (x) { h.push(x); return "21"; }}; var r = parseInt(o); return r + " " + h.join(); });
show("parseInt toPrimitive for radix", function () { var h = []; var o = {[Symbol.toPrimitive]: function (x) { h.push(x); return 8; }}; var r = parseInt("17", o); return r + " " + h.join(); });
show("parseInt operands first", function () { log = []; function a() { log.push("a"); return {toString: rec("conv-a", "10")}; } function b() { log.push("b"); return {valueOf: rec("conv-b", 2)}; } var r = parseInt(a(), b()); return r + " " + log.join(); });
show("parseFloat string hint", function () { return logged(function () { return parseFloat({valueOf: rec("v", "7.5"), toString: rec("t", "9.5")}); }); });
show("parseFloat once", function () { return logged(function () { return parseFloat({toString: rec("s", "1.5e1")}); }); });
show("parseFloat ignores extra args", function () { return logged(function () { return parseFloat("1.5", {valueOf: rec("x", 1)}); }); });
show("parseFloat hook throws", function () { return parseFloat({toString: function () { throw new RangeError("boom"); }}); });
show("parseFloat symbol", function () { return parseFloat(Symbol()); });
show("parseFloat bigint", function () { return [parseFloat(12n), parseFloat(2n ** 70n), parseFloat(Object(5n)), parseFloat(-0)].join(); });
show("parseFloat negative zero", function () { return [Object.is(parseFloat(-0), 0), Object.is(parseFloat("-0"), -0), Object.is(parseFloat("-0x"), -0), Object.is(parseFloat(obj(-0)), 0)].join(); });
show("isNaN number hint", function () { return logged(function () { return isNaN({valueOf: rec("v", NaN), toString: rec("t", "1")}); }); });
show("isNaN once", function () { return logged(function () { return isNaN({valueOf: rec("v", 1)}); }); });
show("isNaN ignores extra args", function () { return logged(function () { return isNaN(1, {valueOf: rec("x", 1)}); }); });
show("isNaN hook throws", function () { return isNaN({valueOf: function () { throw new RangeError("boom"); }}); });
show("isNaN symbol", function () { return isNaN(Symbol()); });
show("isNaN bigint", function () { return isNaN(1n); });
show("isNaN bigint object", function () { return isNaN(Object(1n)); });
show("isNaN bigint from hook", function () { return isNaN({valueOf: function () { return 1n; }}); });
show("isNaN toPrimitive", function () { var h = []; var o = {[Symbol.toPrimitive]: function (x) { h.push(x); return "x"; }}; var r = isNaN(o); return r + " " + h.join(); });
show("isFinite number hint", function () { return logged(function () { return isFinite({valueOf: rec("v", Infinity), toString: rec("t", "1")}); }); });
show("isFinite once", function () { return logged(function () { return isFinite({valueOf: rec("v", 1)}); }); });
show("isFinite hook throws", function () { return isFinite({valueOf: function () { throw new RangeError("boom"); }}); });
show("isFinite symbol", function () { return isFinite(Symbol()); });
show("isFinite bigint", function () { return isFinite(1n); });
show("isFinite bigint object", function () { return isFinite(Object(1n)); });
show("isFinite toPrimitive", function () { var h = []; var o = {[Symbol.toPrimitive]: function (x) { h.push(x); return "5"; }}; var r = isFinite(o); return r + " " + h.join(); });
show("Number.isNaN does not convert", function () { return logged(function () { return [Number.isNaN({valueOf: rec("v", NaN)}), Number.isNaN("x"), Number.isNaN(NaN), Number.isNaN(new Number(NaN)), Number.isNaN(Symbol()), Number.isNaN(1n)].join(); }); });
show("Number.isFinite does not convert", function () { return logged(function () { return [Number.isFinite({valueOf: rec("v", 1)}), Number.isFinite("5"), Number.isFinite(5), Number.isFinite(new Number(5)), Number.isFinite(Symbol()), Number.isFinite(Infinity), Number.isFinite(1n)].join(); }); });
show("Number.parseInt converts", function () { return logged(function () { return Number.parseInt({toString: rec("s", "33")}, {valueOf: rec("r", 8)}); }); });
show("Number.parseFloat converts", function () { return logged(function () { return Number.parseFloat({toString: rec("s", "3.5")}); }); });
show("missing arguments", function () { return [parseInt(), parseFloat(), isNaN(), isFinite(), parseInt(undefined), parseInt(null), parseInt("null", 36), parseFloat(null), isNaN(undefined), isNaN(null), isFinite(null), isFinite(undefined)].join(); });
