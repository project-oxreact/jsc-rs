function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }
function logged(f) { log = []; var r = f(); return r + " [" + log.join(",") + "]"; }
show("number", function () { var o = {valueOf: function () { return 2; }}; var x = 1; x += o; return x; });
show("string", function () { var s = "a"; s += {toString: function () { return "b"; }}; return s; });
show("object on the left", function () { var o = {valueOf: function () { return 3; }}; o += 1; return o; });
show("member", function () { var o = {x: 1}; o.x += {valueOf: function () { return 5; }}; return o.x; });
show("index", function () { var a = [1]; a[0] += {valueOf: function () { return 5; }}; return a[0]; });
show("member object", function () { var o = {x: {valueOf: function () { return 4; }}}; o.x += 1; return typeof o.x + o.x; });
show("order", function () { return logged(function () { var o = {valueOf: rec("l", 1)}; o += {valueOf: rec("r", 2)}; return o; }); });
show("getter once", function () { log = []; var o = {get x() { log.push("get"); return {valueOf: rec("v", 1)}; }, set x(v) { log.push("set" + v); }}; o.x += 1; return log.join(); });
show("throws before the store", function () { var o = {x: 1}; try { o.x += {valueOf: function () { throw new Error("t"); }}; } catch (e) { return o.x + e.message; } });
show("symbol", function () { var s = Symbol(); try { s += {valueOf: function () { return 1; }}; } catch (e) { return e.name + ": " + e.message; } });
show("bigint", function () { var b = 1n; b += {valueOf: function () { return 2n; }}; return b; });
show("bigint mixed", function () { var b = 1n; b += {valueOf: function () { return 2; }}; return b; });
show("loop", function () { var n = 0, o = {valueOf: function () { n++; return 1; }}, s = 0; for (var i = 0; i < 40; i++) s += o; return s + " " + n; });
show("numbers", function () { var s = 0; for (var i = 0; i < 100; i++) s += i; return s; });
show("strings", function () { var s = ""; for (var i = 0; i < 5; i++) s += i; return s; });
show("let and const", function () { let s = "a"; s += {toString: function () { return "z"; }}; const o = {x: 1}; o.x += {valueOf: function () { return 1; }}; return s + o.x; });
