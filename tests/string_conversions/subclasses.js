function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }
function logged(f) { log = []; var r = f(); return r + " [" + log.join(",") + "]"; }
show("sub plain", function () { class S extends String {} var s = new S({toString: function () { return "abc"; }}); return s.length + " " + s[2] + " " + (s instanceof S); });
show("sub explicit", function () { class S extends String { constructor(v) { super(v); } } var s = new S({toString: function () { return "abcd"; }}); return s.length; });
show("sub spread", function () { class S extends String { constructor(...a) { super(...a); } } return new S({toString: function () { return "ab"; }}).length; });
show("sub order", function () { log = []; class S extends String { constructor() { log.push("pre"); super({toString: rec("t", "x")}); log.push("post"); } } new S(); return log.join(); });
show("sub sym", function () { class S extends String { constructor() { super(Symbol("q")); } } return new S(); });
show("sub sym result", function () { class S extends String { constructor() { super({toString: function () { return Symbol(); }}); } } return new S(); });
show("sub toprim", function () { class S extends String {} var o = {}; o[Symbol.toPrimitive] = function (h) { return "h:" + h; }; return new S(o) + ""; });
show("sub chain", function () { class A extends String {} class B extends A {} var b = new B({toString: function () { return "zz"; }}); return b.length + " " + (b instanceof A) + " " + (Object.getPrototypeOf(b) === B.prototype); });
show("sub valueOf only", function () { class S extends String { valueOf() { return "VO"; } } var s = new S("x"); return String(s); });
show("sub toprim override", function () { class S extends String { [Symbol.toPrimitive](h) { return "TP" + h; } } return String(new S("x")); });
show("mixin", function () { var M = function (B) { return class extends B {}; }; class S extends M(String) {} return new S({toString: function () { return "mx"; }}).length; });
show("sub non-string parent", function () { class P { constructor(v) { this.v = v; } } class S extends P { constructor() { super({toString: rec("t", "x")}); } } log = []; var s = new S(); return typeof s.v + log.join(); });
show("sub Number parent not string", function () { class S extends Number { constructor() { super({toString: rec("t", "x"), valueOf: rec("v", 3)}); } } log = []; var s = new S(); return s.valueOf() + log.join(); });
show("sub override", function () { class S extends String { toString() { return "OV"; } } var s = new S("x"); return String(s) + String(s); });
show("sub valueOf only 2", function () { class S extends String { valueOf() { return "VO"; } } return String(new S("x")); });
show("sub toprim 2", function () { class S extends String { [Symbol.toPrimitive](h) { return "TP" + h; } } return String(new S("x")); });
show("sub instance own", function () { class S extends String {} var s = new S("x"); s.toString = function () { return "own"; }; return String(s); });
show("Number sub", function () { class N extends Number { toString() { return "NT"; } } return String(new N(5)); });
show("Boolean sub", function () { class B extends Boolean { valueOf() { return true; } } return String(new B(false)); });
show("arr of subs", function () { class S extends String { toString() { return "E"; } } return String([new S("a"), new S("b")]); });
