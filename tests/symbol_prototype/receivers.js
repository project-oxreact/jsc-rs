// Reading and writing through a symbol primitive: members come from
// Symbol.prototype, nothing can be stored on the primitive, and a script
// property on the prototype is seen by symbols and wrappers alike.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var P = Symbol.prototype, s = Symbol("d");
show("sloppy assign", function () { s.x = 1; return s.x; });
show("strict assign", function () { "use strict"; s.x = 1; return 1; });
show("strict assign description", function () { "use strict"; s.description = "x"; return s.description; });
show("sloppy assign description", function () { s.description = "x"; return s.description; });
show("strict assign toString", function () { "use strict"; s.toString = 1; return 1; });
show("strict assign symbol key", function () { "use strict"; s[Symbol.iterator] = 1; return 1; });
show("strict assign index", function () { "use strict"; s[0] = 1; return 1; });
show("wrapper strict assign description", function () { "use strict"; var w = Object(s); w.description = "x"; return 1; });
show("wrapper sloppy assign description", function () { var w = Object(s); w.description = "x"; return w.description; });
show("wrapper own properties", function () { var w = Object(s); w.x = 1; w.y = 2; return Object.keys(w).join() + JSON.stringify(w) + Object.getOwnPropertyNames(w).join(); });
show("prototype property", function () { P.zork = 5; var r = s.zork + " " + Object(s).zork + " " + ("zork" in P); delete P.zork; return r + " " + s.zork; });
show("prototype writable", function () { P.toString = P.toString; return typeof P.toString; });
show("replaced toString", function () { var old = P.toString; P.toString = function () { return "X"; }; try { return String(s) + " " + s.toString() + " " + Object(s).toString(); } finally { P.toString = old; } });
show("replaced valueOf", function () { var old = P.valueOf; P.valueOf = function () { return 42; }; try { return s.valueOf() + " " + Object(s).valueOf(); } finally { P.valueOf = old; } });
show("sloppy this", function () { P.me = function () { return typeof this; }; try { return s.me(); } finally { delete P.me; } });
show("strict this", function () { P.me2 = function () { "use strict"; return typeof this; }; try { return s.me2(); } finally { delete P.me2; } });
show("strict this identity", function () { P.who = function () { "use strict"; return this === s; }; try { return s.who(); } finally { delete P.who; } });
show("call this", function () { function f() { return typeof this; } function g() { "use strict"; return typeof this; } return f.call(s) + " " + g.call(s); });
show("call this boxes anew", function () { function f() { return this; } var a = f.call(s), b = f.call(s); return (a === b) + " " + (a == s) + " " + (a.valueOf() === s) + " " + (Object.getPrototypeOf(a) === P); });
show("apply this", function () { function f() { return typeof this; } return f.apply(s, []); });
show("frozen prototype", function () { var w = Object(s); Object.freeze(w); w.x = 1; return w.x + " " + Object.isFrozen(w) + " " + Object.isSealed(w); });
show("non-extensible wrapper", function () { var w = Object(s); Object.preventExtensions(w); w.x = 1; return w.x + " " + Object.isExtensible(w); });
show("wrapper without a prototype", function () { var w = Object(s); Object.setPrototypeOf(w, null); return typeof w.valueOf + " " + w.description; });
show("deleted member", function () { var w = Object(s); return delete w.toString; });
show("wrapper in", function () { return ("description" in Object(s)) + " " + ("toString" in Object(s)) + " " + Object(s).hasOwnProperty("x"); });
