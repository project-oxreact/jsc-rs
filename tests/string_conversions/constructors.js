function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }
function logged(f) { log = []; var r = f(); return r + " [" + log.join(",") + "]"; }
show("new nt", function () { function F() { return new.target; } return typeof new String({toString: function () { return "n"; }}); });
show("shadowed", function () { var String = function (v) { return "sh"; }; return String({toString: function () { return "x"; }}); });
show("big", function () { return String("x".repeat(20000)).length + " " + new String("y".repeat(16384)).length; });
show("big hook", function () { return String({toString: function () { return "z".repeat(30000); }}).length; });
show("big arr", function () { var a = []; for (var i = 0; i < 300; i++) a.push("abcdefghij"); return String(a).length; });
show("sym wrapper", function () { return String(Object(Symbol("w"))); });
show("sym wrapper new", function () { return new String(Object(Symbol("w"))); });
show("sym wrapper toString", function () { return String(Object(Symbol("w")).toString()); });
show("sym toStringTag", function () { var o = {}; o[Symbol.toStringTag] = "Tg"; return String(o); });
show("bigint wrapper", function () { return String(Object(12n)) + String(Object(Symbol.iterator) === 1); });
show("prim", function () { return [String(1), String("s"), String(true), String(null), String(undefined), String(1n), String(NaN), String(-0)].join(); });
show("new prim", function () { return [new String(1), new String(null), new String(undefined), new String(1n), new String(-0)].join("|") + new String().length; });
show("String length prop", function () { return String.length + " " + new String("ab").length; });
