function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
function d(o, k) { var x = Object.getOwnPropertyDescriptor(o, k); if (x === undefined) return "none"; return [typeof x.value === "string" ? JSON.stringify(x.value) : typeof x.value, x.writable, x.enumerable, x.configurable].join("/"); }
var w = Object(10n), z = Object(0n), neg = Object(-255n);
show("typeof", function () { return typeof w + typeof BigInt + typeof BigInt.prototype + typeof Object(1n).valueOf() + typeof 1n; });
show("identity", function () { return (w === w) + " " + (Object(10n) === Object(10n)) + " " + (Object(w) === w) + " " + (w == 10n) + " " + (w === 10n) + " " + Object.is(w, w) + " " + (w == Object(10n)); });
show("valueOf", function () { return w.valueOf() + " " + (w.valueOf() === 10n) + " " + (10n).valueOf() + " " + typeof (1n).valueOf(); });
show("toString", function () { return w.toString() + " " + neg.toString(16) + " " + (255n).toString(2) + " " + (-255n).toString(36) + " " + (0n).toString(10) + " " + z.toString(2) + " " + (255n).toString(undefined); });
show("toString radix err", function () { return (1n).toString(1); });
show("toString radix err2", function () { return (1n).toString(37); });
show("toString radix err3", function () { return (1n).toString(Infinity); });
show("toString radix conv", function () { return (255n).toString("16") + (255n).toString(16.9) + (255n).toString(null === 1 ? 1 : true ? 8 : 0); });
show("toString radix NaN", function () { return (255n).toString(NaN); });
show("toString radix wrapper", function () { return (255n).toString(new Number(16)); });
show("toLocaleString", function () { return (1234567n).toLocaleString() + " " + (-5n).toLocaleString() + " " + (0n).toLocaleString(); });
show("proto", function () { return (Object.getPrototypeOf(w) === BigInt.prototype) + " " + (Object.getPrototypeOf(1n) === BigInt.prototype) + " " + (w.constructor === BigInt) + " " + (1n).constructor.name + " " + (w instanceof BigInt) + " " + (1n instanceof BigInt) + " " + (Object.getPrototypeOf(BigInt.prototype) === Object.prototype); });
show("proto names", function () { return Object.getOwnPropertyNames(BigInt.prototype).join() + "|" + Object.getOwnPropertySymbols(BigInt.prototype).map(String).join(); });
show("BigInt names", function () { return Object.getOwnPropertyNames(BigInt).join(); });
show("descs", function () { return d(BigInt, "prototype") + " " + d(BigInt, "length") + " " + d(BigInt, "name") + " " + d(BigInt, "asIntN") + " " + d(BigInt, "asUintN") + " " + d(BigInt.prototype, "constructor") + " " + d(BigInt.prototype, "toString") + " " + d(BigInt.prototype, "valueOf") + " " + d(BigInt.prototype, "toLocaleString") + " " + d(BigInt.prototype, Symbol.toStringTag); });
show("fn names", function () { return BigInt.name + BigInt.length + " " + BigInt.prototype.toString.name + BigInt.prototype.toString.length + " " + BigInt.prototype.valueOf.name + BigInt.prototype.valueOf.length + " " + BigInt.prototype.toLocaleString.name + BigInt.prototype.toLocaleString.length + " " + BigInt.asIntN.name + BigInt.asIntN.length + BigInt.asUintN.length; });
show("BigInt.prototype value", function () { return BigInt.prototype.valueOf(); });
show("BigInt.prototype toString", function () { return BigInt.prototype.toString(); });
show("recv valueOf", function () { var r = []; [undefined, null, 1, "1", true, {}, [], Symbol(), new Number(1), Object(Symbol())].forEach(function (v) { try { BigInt.prototype.valueOf.call(v); } catch (e) { r.push(e.name + ":" + e.message); } }); return r.join("|"); });
show("recv toString", function () { var r = []; [undefined, null, 1, "1", true, {}, [], Symbol(), new Number(1)].forEach(function (v) { try { BigInt.prototype.toString.call(v); } catch (e) { r.push(e.name + ":" + e.message); } }); return r.join("|"); });
show("recv toLocaleString", function () { var r = []; [undefined, 1, {}].forEach(function (v) { try { BigInt.prototype.toLocaleString.call(v); } catch (e) { r.push(e.name + ":" + e.message); } }); return r.join("|"); });
show("recv ok", function () { return BigInt.prototype.valueOf.call(5n) + " " + BigInt.prototype.valueOf.call(w) + " " + BigInt.prototype.toString.call(w, 2) + " " + BigInt.prototype.toString.call(Object(7n)); });
show("radix before recv", function () { return BigInt.prototype.toString.call(1, 1); });
show("radix before recv2", function () { return BigInt.prototype.toString.call({}, 99); });
show("new BigInt", function () { return new BigInt(1); });
show("new BigInt none", function () { return new BigInt(); });
