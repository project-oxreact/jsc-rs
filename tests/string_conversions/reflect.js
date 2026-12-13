function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }
function logged(f) { log = []; var r = f(); return r + " [" + log.join(",") + "]"; }
show("Reflect.construct", function () { var s = Reflect.construct(String, [{toString: function () { return "rc"; }}]); return s.length + typeof s; });
show("Reflect.construct nt", function () { function F() {} var s = Reflect.construct(String, [{toString: function () { return "rcn"; }}], F); return s.length + " " + (Object.getPrototypeOf(s) === F.prototype); });
show("Reflect.construct class", function () { class S extends String {} var s = Reflect.construct(S, [{toString: function () { return "rcc"; }}]); return s.length + " " + (s instanceof S); });
show("Reflect.apply", function () { return Reflect.apply(String, null, [{toString: function () { return "ra"; }}]); });
