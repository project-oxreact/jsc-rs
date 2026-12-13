function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var log = [];
function rec(name, v) { return function () { log.push(name); return v; }; }

show("sub number", function () { class X extends Number {} return [+new X(4), Number(new X(5)), +new X(), +new X("6")].join("|"); });
show("sub number valueOf", function () { class X extends Number { valueOf() { return 42; } } return +new X(1) + " " + Number(new X(1)); });
show("sub number toString only", function () { class X extends Number { valueOf() { return {}; } toString() { return "43"; } } return +new X(1); });
show("sub number toprim", function () { class X extends Number { [Symbol.toPrimitive](h) { return h === "number" ? 44 : 0; } } return +new X(1) + " " + Number(new X(1)); });
show("sub number toprim default", function () { class X extends Number { [Symbol.toPrimitive](h) { return h; } } return Number(new X(1)); });
show("sub string", function () { class X extends String {} return [+new X("7"), Number(new X(" 8 ")), +new X("a")].join("|"); });
show("sub string valueOf", function () { class X extends String { valueOf() { return "45"; } } return +new X("1") + " " + Number(new X("1")); });
show("sub string toString", function () { class X extends String { toString() { return "46"; } } return +new X("1"); });
show("sub boolean", function () { class X extends Boolean {} return [+new X(true), +new X(false), Number(new X(1))].join("|"); });
show("sub boolean valueOf", function () { class X extends Boolean { valueOf() { return 47; } } return +new X(false) + " " + Number(new X(false)); });
show("sub chain", function () { class A extends Number { valueOf() { return 1; } } class B extends A {} class C extends B { valueOf() { return super.valueOf() + 1; } } return +new B(9) + " " + +new C(9); });
show("sub super hook", function () { class X extends Number { constructor(v) { super(v); } } return +new X({valueOf: rec("v", 48)}) + " " + new X({valueOf: function () { return 49; }}).valueOf(); });
show("sub super hook order", function () { log = []; class X extends Number { constructor() { log.push("pre"); super({valueOf: rec("v", 1)}); log.push("post"); } } new X(); return log.join(); });
show("sub default ctor hook", function () { class X extends Number {} return new X({valueOf: function () { return 50; }}).valueOf(); });
show("sub super sym", function () { class X extends Number { constructor() { super(Symbol()); } } return new X(); });
show("sub super bigint", function () { class X extends Number { constructor() { super(5n); } } return new X().valueOf(); });
show("sub super bigint obj", function () { class X extends Number { constructor() { super({valueOf: function () { return 6n; }}); } } return new X().valueOf(); });
show("sub new.target", function () { class X extends Number { constructor(v) { super(v); this.nt = new.target === X; } } return new X(3).nt + " " + (new X(3) instanceof Number); });
show("Reflect.construct nt", function () { function F() {} F.prototype = {tag: 1}; var n = Reflect.construct(Number, [{valueOf: function () { return 51; }}], F); return n.tag + " " + Number.prototype.valueOf.call(n) + " " + Object.getPrototypeOf(n) === F.prototype; });
show("Reflect.construct nt2", function () { function F() {} var n = Reflect.construct(Number, [{valueOf: function () { return 51; }}], F); return Object.getPrototypeOf(n) === F.prototype; });
show("Reflect.construct class", function () { class X extends Number {} var n = Reflect.construct(X, [{valueOf: function () { return 52; }}]); return n.valueOf() + " " + (n instanceof X); });
show("mixin", function () { var M = function (B) { return class extends B {}; }; class X extends M(Number) {} return +new X(53) + " " + Number(new X({valueOf: function () { return 54; }})); });
show("shadowed Number", function () { var Number = function (v) { return "shadow"; }; return Number({valueOf: function () { return 1; }}); });
show("super non-number parent", function () { class P { constructor(v) { this.v = v; } } class X extends P { constructor() { super({valueOf: rec("v", 1)}); } } log = []; var x = new X(); return typeof x.v + " [" + log.join() + "]"; });
show("super Boolean parent", function () { class X extends Boolean { constructor() { super({valueOf: rec("v", 0)}); } } log = []; var x = new X(); return x.valueOf() + " [" + log.join() + "]"; });
show("super hook", function () { class X extends Number { constructor() { super({valueOf: function () { return 6; }}); } } return new X().valueOf(); });
