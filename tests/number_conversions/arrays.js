function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }

show("arr basic", function () { return [+[], +[0], +[" 7 "], +[true], +[null], +[undefined], +[,], +[[]], +[[[8]]], +["1", "2"], +[{}], +[1n], +[NaN], +[-0], +[1e21], +["0x10"]].join("|"); });
show("Number arr", function () { return [Number([]), Number([9]), Number([[1, 2]]), Number([2.5]), Number(["abc"])].join("|"); });
show("arr elem hook", function () { log = []; var r = +[{toString: rec("t", "5")}]; return r + log.join(); });
show("arr elem valueOf toString", function () { log = []; var r = +[{valueOf: rec("v", 1), toString: rec("t", "6")}]; return r + log.join(); });
show("arr elem toprim", function () { log = []; var o = {}; o[Symbol.toPrimitive] = function (h) { log.push(h); return "7"; }; var r = +[o]; return r + log.join(); });
show("arr multi hook", function () { log = []; var r = +[{toString: rec("a", "1")}, {toString: rec("b", "2")}]; return r + log.join(); });
show("arr symbol", function () { return +[Symbol()]; });
show("arr join override", function () { var a = [1, 2]; a.join = function () { return "13"; }; return +a + " " + Number(a); });
show("arr join non callable", function () { var a = [5]; a.join = 1; return +a; });
show("arr join object", function () { var a = [5]; a.join = function () { return {}; }; return +a; });
show("arr toString override", function () { var a = [5]; a.toString = function () { return "14"; }; return +a; });
show("arr valueOf override", function () { var a = [5, 6]; a.valueOf = function () { return 15; }; return +a; });
show("arr valueOf prim then", function () { var a = [5]; a.valueOf = function () { return {}; }; return +a; });
show("Array.prototype.join override", function () { var p = Array.prototype.join; Array.prototype.join = function () { return "16"; }; try { return +[1, 2] + " " + Number([]); } finally { Array.prototype.join = p; } });
show("Array.prototype.toString override", function () { var p = Array.prototype.toString; Array.prototype.toString = function () { return "17"; }; try { return +[1, 2]; } finally { Array.prototype.toString = p; } });
show("cycle", function () { var a = []; a[0] = a; return +a + " " + Number(a); });
show("cycle 2", function () { var a = [1]; a[1] = [a]; return Number(a); });
show("sparse", function () { var a = []; a[3] = 5; return +a + " " + Number(new Array(1)) + " " + +new Array(3); });
show("array getter", function () { var l = []; var a = [0]; Object.defineProperty(a, 0, {get: function () { l.push("g"); return "4"; }}); var r = +a; return r + l.join(); });
show("array length", function () { var a = [3]; a.length = 1; return +a; });
show("big array", function () { var a = []; for (var i = 0; i < 200; i++) a.push(0); return +a + " " + Number(new Array(500)); });
show("arguments obj", function () { return (function () { return +arguments; })(); });
show("string conv", function () { return [+"", +" ", +"1e3", +"-0", +"Infinity", +"0b11", +"1_0"].join("|"); });
show("proxy receiver", function () { var a = [9], p = new Proxy(a, {}); var result = +p + " " + Number(new Proxy({}, {})); a.join = function () { return this === p ? "12" : "3"; }; result += " " + +p; a.toString = function () { return this === p ? "5" : "4"; }; return result + " " + Number(p); });
show("proxy revoked", function () { var q = Proxy.revocable([], {}); q.revoke(); try { return +q.proxy; } catch (e) { return e.name; } });
