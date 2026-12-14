// SPDX-License-Identifier: BSD-3-Clause
const D = Temporal.PlainDate;
const bag = {calendar: "buddhist", day: 31, month: 2, year: 2567};
const date = D.from(bag);
function text(d) { return `[${d}]`; }
function rejects(f, type) {
    try { f(); throw "accepted"; }
    catch (e) { if (!(e instanceof type)) throw e; print(e.name); }
}
print(text(date), date.eraYear, date.day);
print(text(D.from({year: 2000, month: 2, day: 29})));
rejects(() => D.from(bag, {overflow: "reject"}), RangeError);
rejects(() => D.from({...bag, day: 0}), RangeError);
let order = "";
const observed = new Proxy(bag, {get(t, k) { order += k + " "; gc(); return t[k]; }});
print(text(D.from(observed, {get overflow() {order += "overflow"; return "constrain";}})), order);
Object.defineProperty(Object.prototype, "monthCode", {
    configurable: true, get() { gc(); print("inherited"); return "M03"; }
});
rejects(() => D.from(bag), RangeError);
delete Object.prototype.monthCode;
const proto = D.prototype;
const saved = proto.toString;
Object.defineProperty(date, "toString", {configurable:true, get() {
    print("own"); gc(); return () => "overridden";
}});
print(text(date));
delete date.toString;
Object.defineProperty(proto, "toString", {configurable:true, get() {
    print("prototype"); return saved;
}});
print(text(date));
Object.defineProperty(proto, "toString", {configurable:true, writable:true, value:saved});
Object.defineProperty(Object.prototype, Symbol.toPrimitive, {configurable:true, get() {
    print("symbol"); return hint => hint;
}});
print(text(date));
delete Object.prototype[Symbol.toPrimitive];
date[Symbol.toPrimitive] = () => ({});
rejects(() => text(date), TypeError);
delete date[Symbol.toPrimitive];
gc();
print(text(date));
