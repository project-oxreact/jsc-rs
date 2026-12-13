// Constructing, calling and boxing numbers and booleans, and the identity of a wrapper.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var N = Number, B = Boolean, n = new Number(2), b = new Boolean(true);
show("construct", function () { var n = new Number(5), b = new Boolean(0); return typeof n + typeof b + (n === 5) + (n == 5) + (b == false) + (b ? "t" : "f"); });
show("call forms", function () { return Number("12") + Number() + Number(null) + Number(true) + " " + Boolean("") + Boolean(0) + Boolean({}) + Boolean(); });
show("var forms", function () { return N("7") + 1 + " " + typeof new N(3) + " " + B(1) + " " + typeof new B(1); });
show("Object(prim)", function () { return typeof Object(1) + typeof Object(true) + typeof new Object(false); });
show("Object(1)", function () { return typeof Object(1); });
show("Object(true)", function () { return typeof Object(true); });
show("new Number", function () { return typeof new Number(1); });
show("new Boolean", function () { return typeof new Boolean(false); });
show("new Number()", function () { return typeof new Number(); });
show("Number()", function () { return Number(); });
show("valueOf", function () { return new Number(5).valueOf() + 1 + " " + new Boolean(true).valueOf() + " " + (1).valueOf() + true.valueOf(); });
show("toString", function () { return new Number(255).toString(16) + (255).toString(2) + new Boolean(true).toString() + false.toString() + (-1.5).toString(); });
show("toFixed", function () { return (1.005).toFixed(2); });
show("(1).toString", function () { return (1).toString(2) + (255).toString(16) + (1.5).toString(); });
show("true.toString", function () { return true.toString() + false.valueOf(); });
show("identity", function () { var a = new Number(1), b = new Number(1); return (a === a) + " " + (a === b) + " " + Object.is(a, a) + Object.is(a, b) + " " + (Object(a) === a) + " " + (Object(1) === Object(1)) + " " + [a].includes(a) + [a].includes(b) + new Set([a, b, a]).size + new Map([[a, 1]]).get(a); });
show("typeof/truthy", function () { return typeof new Number(0) + (new Number(0) ? "t" : "f") + (new Boolean(false) ? "t" : "f") + (!new Number(0)) + (new Number(0) || "x").constructor.name; });
show("object ops", function () { var n = new Number(5); n.x = 1; n.y = 2; return Object.keys(n).join() + JSON.stringify(n) + " " + Object.getOwnPropertyNames(n).join() + " " + Object.isExtensible(n) + Object.isFrozen(n) + " " + Object.getOwnPropertySymbols(n).length + Reflect.ownKeys(n).length + JSON.stringify(Object.getOwnPropertyDescriptors(n)); });
show("freeze", function () { var n = new Number(5); Object.freeze(n); n.z = 1; return n.z + " " + Object.isFrozen(n) + (n + 1); });
show("sealed", function () { var w = new Number(3); Object.preventExtensions(w); w.q = 1; return w.q + " " + (w + 1) + Object.isExtensible(w) + Object.isSealed(w); });
show("bigint", function () { return new Number(5n) + Number(2n) + " " + typeof new Number(10n); });
show("reflect number", function () { var n = Reflect.construct(Number, ['17']); return (n instanceof Number) + " " + n.valueOf(); });
show("reflect boolean", function () { var b = Reflect.construct(Boolean, [0], Boolean); return (b instanceof Boolean) + " " + b.valueOf(); });
