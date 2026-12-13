// Number and Boolean as constructors and prototypes: what they hold and how it is attributed.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var N = Number, B = Boolean, n = new Number(2), b = new Boolean(true);
show("typeof Number.prototype", function () { return typeof Number.prototype; });
show("Number.prototype names", function () { return Object.getOwnPropertyNames(Number.prototype).join(); });
show("Boolean.prototype names", function () { return Object.getOwnPropertyNames(Boolean.prototype).join(); });
show("Number names", function () { return Object.getOwnPropertyNames(Number).join(); });
show("typeof values", function () { return typeof Number + typeof Boolean + typeof Number.prototype + typeof Boolean.prototype; });
show("descriptors", function () { function d(o, k) { var x = Object.getOwnPropertyDescriptor(o, k); return x ? [typeof x.value, x.writable, x.enumerable, x.configurable].join("/") : "none"; } return d(Number, "prototype") + " " + d(Number.prototype, "constructor") + " " + d(Number.prototype, "toFixed") + " " + d(Number, "EPSILON") + " " + d(Number, "isNaN") + " " + d(Boolean.prototype, "toString") + " " + d(Number, "length") + " " + d(Number, "name"); });
show("fn props", function () { return Number.prototype.toFixed.name + Number.prototype.toFixed.length + " " + Number.prototype.toString.length + Number.prototype.valueOf.name + " " + Number.name + Number.length + Boolean.name + Boolean.length + " " + Boolean.prototype.toString.name; });
show("statics", function () { return [Number.isNaN(NaN), Number.isFinite(1), Number.isInteger(2.5), Number.isSafeInteger(2), Number.parseInt("12px"), Number.parseFloat("1.5e2x"), Number.isNaN("x")].join(); });
show("static values", function () { var f = Number.isNaN, g = Number.parseInt; return [f(NaN), g("ff", 16), Number.MAX_SAFE_INTEGER, Number.EPSILON > 0, Number.MIN_VALUE, Number.MAX_VALUE, Number.POSITIVE_INFINITY, Number.NaN].join(); });
show("proto chain", function () { return (Object.getPrototypeOf(Number.prototype) === Object.prototype) + " " + (Object.getPrototypeOf(new Number(1)) === Number.prototype) + (Object.getPrototypeOf(new Boolean(1)) === Boolean.prototype) + " " + (new Number(1).constructor === Number) + " " + (true.constructor === Boolean); });
show("instanceof", function () { return (new Number(1) instanceof Number) + " " + (1 instanceof Number) + " " + (new Boolean(1) instanceof Boolean) + (new Number(1) instanceof Boolean) + " " + (Object(1) instanceof Number); });
show("prototype objects", function () { return Number.prototype.valueOf() + " " + Boolean.prototype.valueOf() + " " + Number.prototype.toString() + Boolean.prototype.toString() + " " + (Number.prototype + 1) + " " + typeof Number.prototype; });
show("Number.prototype ops", function () { return Number.prototype.toFixed(2) + " " + Boolean.prototype.valueOf() + " " + (Number.prototype == 0) + (Boolean.prototype == false); });
show("global", function () { return (globalThis.Number === Number) + " " + (globalThis.Boolean === Boolean); });
show("proto of 1", function () { return Object.getPrototypeOf(1) === Number.prototype; });
show("proto of true", function () { return Object.getPrototypeOf(true) === Boolean.prototype; });
show("constructor", function () { return (1).constructor === Number; });
show("Number.length", function () { return Number.length + " " + Number.name; });
