function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
class N extends Number {}
class S extends String {}
class B extends Boolean {}
show("instanceof", function () { var n = new N(1), s = new S("a"), b = new B(1); return [n instanceof Number, n instanceof String, s instanceof String, s instanceof Number, b instanceof Boolean, b instanceof Number, Number.prototype.isPrototypeOf(n), N.prototype.isPrototypeOf(n), S.prototype.isPrototypeOf(n), (1) instanceof N, ({}) instanceof N, new Number(1) instanceof N, new String("a") instanceof S].join(); });
show("S override method call", function () { class X extends String { toUpperCase() { return "own"; } } return new X("a").toUpperCase(); });
show("S added method", function () { class X extends String { shout() { return this.toUpperCase() + "!"; } } return new X("a").shout(); });
show("S added method idx", function () { class X extends String { first() { return this[0]; } last() { return this.charAt(this.length - 1); } } var x = new X("abc"); return x.first() + x.last(); });
show("S getter length", function () { class X extends String { get len2() { return this.length * 2; } } return new X("abc").len2; });
show("S this in ctor", function () { class X extends String { constructor(a) { super(a); this.n = this.length; } } return new X("abcd").n; });
show("S keys with extra", function () { class X extends String { constructor(a) { super(a); this.z = 1; this[7] = 2; } } return Object.keys(new X("ab")).join(); });
show("S own names order", function () { class X extends String { constructor(a) { super(a); this.z = 1; } } return Object.getOwnPropertyNames(new X("ab")).join(); });
show("N Object.keys extra", function () { class X extends Number { constructor(a) { super(a); this.z = 1; } } return Object.keys(new X(2)).join() + JSON.stringify(Object.getOwnPropertyNames(new X(2))); });
show("acc proto", function () { function F() {} Object.defineProperty(F, "prototype", {get: function () { return {}; }}); return Reflect.construct(Number, [1], F); });
show("acc proto S", function () { function F() {} Object.defineProperty(F, "prototype", {get: function () { return {}; }}); return Reflect.construct(String, ["a"], F); });
show("proto replaced later", function () { class X extends Number {} var x = new X(1); Object.setPrototypeOf(X.prototype, Boolean.prototype); return typeof x.valueOf; });
show("class heritage prototype changed", function () { var old = Number.prototype; return Object.getOwnPropertyDescriptor(Number, "prototype").writable; });
show("heritage Number.prototype swap", function () { var P = Number.prototype; class X extends Number {} return Object.getPrototypeOf(X.prototype) === P; });
show("extends Number.prototype error", function () { class X extends Number.prototype {} });
show("extends null proto Number", function () { function F() {} F.prototype = null; Object.setPrototypeOf(F, Number); class X extends F {} return Object.getPrototypeOf(X.prototype); });
show("super in fn ctor chain", function () { function F(v) { return Reflect.construct(String, [v], new.target); } class X extends F { constructor() { super("hey"); } } var x = new X; return (x instanceof X) + " " + x.length; });
show("static inheritance", function () { class X extends Number {} X.k = 1; class Y extends X {} return Y.k + " " + Y.isInteger(1) + Object.hasOwn(Y, "isInteger"); });
show("class prototype desc", function () { class X extends Number {} var d = Object.getOwnPropertyDescriptor(X, "prototype"); return d.writable + " " + d.enumerable + " " + d.configurable; });
show("toString.call etc", function () { class X extends Number {} return X.prototype.toString === Number.prototype.toString; });
show("Number.prototype members via sub", function () { class X extends Number {} return X.prototype.valueOf === Number.prototype.valueOf; });
show("sub proto valueOf", function () { class X extends Number {} return X.prototype.valueOf(); });
show("sub proto valueOf S", function () { class X extends String {} return X.prototype.valueOf(); });
show("sub proto valueOf recv", function () { class X extends Number {} return Number.prototype.valueOf.call(X.prototype); });
show("exotic length on S.prototype", function () { class X extends String {} return X.prototype.length; });
show("S sub proto idx", function () { class X extends String {} var x = new X("ab"); return Object.getPrototypeOf(x)[0]; });
show("N async", function () { class X extends Number { async m() { return this + 1; } } return typeof new X(1).m; });
show("N gen", function () { class X extends String { *chars() { for (var i = 0; i < this.length; i++) yield this[i]; } } return [...new X("abc").chars()].join(); });
show("S iter", function () { class X extends String { *[Symbol.iterator]() { yield "custom"; } } return [...new X("abc")].join(); });
