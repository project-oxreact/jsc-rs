// SPDX-License-Identifier: BSD-3-Clause
function leaf() { return leaf.caller; }
function outer() { return leaf(); }
print("inactive", leaf.caller === null, leaf() === null, outer() === outer);
var getter = Object.getOwnPropertyDescriptor(Function.prototype, "caller").get;
function inspect() { return getter.call(observed); }
function observed() { return inspect(); }
function observe() { return observed(); }
print("extracted", observe() === observe, getter.call(observed) === null);
function recur(n) { return n ? recur(n - 1) : recur.caller; }
print("recursive", recur(2) === recur, recur.caller === null);
function factory() { return function sameBody(other) { return other.caller; }; }
var a = factory(), b = factory();
function closures() { return a(a) === closures && a(b) === null; }
print("closures", closures());
function forwarded() {
    return leaf.call(null) === forwarded && leaf.apply(null, []) === forwarded &&
        Reflect.apply(leaf, null, []) === forwarded && leaf.bind(null)() === forwarded &&
        new Proxy(leaf, {})() === forwarded;
}
print("forwarded", forwarded());
function strictCaller() { "use strict"; return leaf(); }
function* generator() { yield leaf(); }
var arrow = () => leaf();
print("visibility", strictCaller() === null, generator().next().value === null,
      [0].map(leaf)[0] === null, arrow() === arrow);
function ctor() { this.value = leaf(); }
print("construct", new ctor().value === ctor, Reflect.construct(ctor, []).value === ctor);
function escape(n) {
    return (function(value) {
        if (value) return n;
        var first = leaf();
        gc();
        return first === leaf() ? first : null;
    })();
}
var first = escape(41), second = escape(42);
gc();
print("escaped", first !== second, first(true), second(true));
function throws() { throw leaf(); }
try { throws(); } catch (e) { print("unwind", e === throws, leaf.caller === null); }
function listLength() { seen = listLength.caller; return 0; }
var seen;
function applyList() {
    var list = Object.defineProperty({}, "length", { get: listLength });
    var direct = leaf.apply(null, list) === applyList && seen === applyList;
    var borrowed = Function.prototype.apply.call(leaf, null, list) === applyList && seen === null;
    return direct && borrowed && Reflect.apply(leaf, null, list) === applyList && seen === null;
}
print("apply list", applyList());
