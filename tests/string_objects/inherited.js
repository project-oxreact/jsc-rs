// An index written through an object that inherits from a string object: the characters are virtual, so the write creates an own property.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
function d(o, k) { var x = Object.getOwnPropertyDescriptor(o, k); return x === undefined ? "none" : [typeof x.value === "string" ? JSON.stringify(x.value) : typeof x.value, x.writable, x.enumerable, x.configurable].join("/"); }
show("sloppy idx", function () { var o = Object.create(new String("ab")); o[0] = "z"; return o[0] + " " + d(o, "0") + " " + Object.keys(o).join(); });
show("strict idx", function () { "use strict"; var o = Object.create(new String("ab")); o[0] = "z"; return o[0] + " " + d(o, "0"); });
show("beyond", function () { var o = Object.create(new String("ab")); o[5] = "z"; return o[5] + " " + d(o, "5"); });
show("length", function () { var o = Object.create(new String("ab")); o.length = 9; return o.length + " " + d(o, "length"); });
show("length strict", function () { "use strict"; var o = Object.create(new String("ab")); o.length = 9; return o.length; });
show("named", function () { var o = Object.create(new String("ab")); o.x = 1; return d(o, "x"); });
show("Reflect.set", function () { var o = Object.create(new String("ab")); return Reflect.set(o, 0, "z") + " " + d(o, "0"); });
show("Reflect.set recv", function () { var s = new String("ab"); var r = {}; return Reflect.set(s, 0, "z", r) + " " + d(r, "0") + d(s, "0"); });
show("own wrapper set", function () { var s = new String("ab"); s[0] = "q"; return s[0]; });
show("two deep", function () { var o = Object.create(Object.create(new String("ab"))); o[1] = "z"; return o[1] + " " + d(o, "1"); });
show("array proto non-writable", function () { var p = []; Object.defineProperty(p, "0", {value: 1, writable: false}); var o = Object.create(p); o[0] = 2; return o[0] + " " + d(o, "0"); });
show("plain proto non-writable", function () { var p = {}; Object.defineProperty(p, "0", {value: 1, writable: false}); var o = Object.create(p); o[0] = 2; return o[0] + " " + d(o, "0"); });
show("plain named non-writable", function () { var p = {}; Object.defineProperty(p, "k", {value: 1, writable: false}); var o = Object.create(p); o.k = 2; return o.k + " " + d(o, "k"); });
show("frozen proto idx", function () { var p = Object.freeze([1]); var o = Object.create(p); o[0] = 2; return o[0] + " " + d(o, "0"); });
show("String proto itself", function () { String.prototype[0] = "q"; var r = ("abc")[0] + String.prototype[0]; delete String.prototype[0]; return r; });
show("prim string", function () { var s = "ab"; s[0] = "z"; return s; });
show("Object.create ctrl", function () { var o = Object.create(new String("ab")); o[0] = "z"; return Object.getOwnPropertyNames(o).join(); });
function mk() { return Object.create(new String("ab")); }
show("nonext sloppy", function () { var o = mk(); Object.preventExtensions(o); o[0] = "z"; return o[0] + " " + d(o, "0"); });
show("nonext strict", function () { "use strict"; var o = mk(); Object.preventExtensions(o); o[0] = "z"; return o[0]; });
show("frozen strict", function () { "use strict"; var o = Object.freeze(mk()); o[0] = "z"; return o[0]; });
show("own existing", function () { var o = mk(); Object.defineProperty(o, "0", {value: "q", writable: true, configurable: true}); o[0] = "z"; return o[0] + d(o, "0"); });
show("own readonly", function () { var o = mk(); Object.defineProperty(o, "0", {value: "q", writable: false, configurable: true}); o[0] = "z"; return o[0] + d(o, "0"); });
show("setter beyond", function () { var p = {}; var log = []; Object.defineProperty(p, "5", {set: function (v) { log.push("set" + v); }, configurable: true}); var s = new String("ab"); Object.setPrototypeOf(s, p); var o = Object.create(s); o[5] = "z"; return log.join() + d(o, "5"); });
show("readonly above", function () { var p = {}; Object.defineProperty(p, "0", {value: "pp", writable: false}); var s = new String("ab"); Object.setPrototypeOf(s, p); var o = Object.create(s); o[0] = "z"; return o[0] + d(o, "0"); });
show("readonly above beyond", function () { var p = {}; Object.defineProperty(p, "5", {value: "pp", writable: false}); var s = new String("ab"); Object.setPrototypeOf(s, p); var o = Object.create(s); o[5] = "z"; return o[5] + d(o, "5"); });
show("readonly below", function () { var s = new String("ab"); var m = Object.create(s); Object.defineProperty(m, "0", {value: "mm", writable: false}); var o = Object.create(m); o[0] = "z"; return o[0] + d(o, "0"); });
show("array receiver", function () { var o = []; Object.setPrototypeOf(o, new String("ab")); o[0] = "z"; return o[0] + d(o, "0") + o.length; });
show("array receiver len", function () { var o = [1,2,3]; Object.setPrototypeOf(o, new String("ab")); o[1] = "z"; return o[1] + d(o, "1") + o.length; });
show("sym", function () { var o = mk(); o[Symbol.iterator] = 1; return typeof o[Symbol.iterator]; });
show("big index", function () { var o = mk(); o[4294967295] = 1; o[4294967294] = 2; return d(o, "4294967295") + d(o, "4294967294"); });
show("neg", function () { var o = mk(); o[-1] = 1; return d(o, "-1"); });
show("str idx key", function () { var o = mk(); o["1"] = "z"; return d(o, "1"); });
show("01 key", function () { var o = mk(); o["01"] = "z"; return d(o, "01"); });
show("compound", function () { var o = mk(); o[0] += "x"; return o[0] + d(o, "0"); });
show("inc", function () { var o = mk(); o[0]++; return String(o[0]) + d(o, "0"); });
show("Reflect.set 2", function () { var o = mk(); return Reflect.set(o, 1, "z") + d(o, "1"); });
show("Reflect.set explicit recv", function () { var s = new String("ab"); var r = {}; return Reflect.set(s, 1, "z", r) + d(r, "1"); });
show("Reflect.set proto recv", function () { var s = new String("ab"); var o = Object.create(s); return Reflect.set(s, 1, "z", o) + d(o, "1"); });
show("assign", function () { var o = mk(); Object.assign(o, {0: "z"}); return d(o, "0"); });
show("assign array", function () { var o = mk(); Object.assign(o, ["a"]); return d(o, "0"); });
show("for-in assign", function () { var o = mk(); for (o[0] in {k: 1}) ; return d(o, "0"); });
show("spread/other", function () { var o = mk(); o[0] = "z"; var c = Object.assign({}, o); return JSON.stringify(c) + Object.keys(o).join(); });
