// What replaces, removes or shadows `Symbol.iterator`: an own property, a
// prototype's, a non-callable value, a missing method.
function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name); } }
function count(it) { var n = 0; for (var x of it) { n++; if (n > 20) break; } return n; }
function spreadCount(it) { return [...it].length; }
var empty = function () { return [][Symbol.iterator](); };
show("map plain", function () { return count(new Map([[1, 2], [3, 4]])); });
show("set plain", function () { return count(new Set([1, 2, 3])); });
show("array plain", function () { return count([1, 2]) + " " + spreadCount([1, 2, 3]); });
show("string plain", function () { return count("abc") + " " + spreadCount("héllo"); });
show("map own noncallable", function () { var m = new Map([[1, 2]]); m[Symbol.iterator] = 5; return count(m); });
show("map own noncallable spread", function () { var m = new Map([[1, 2]]); m[Symbol.iterator] = 5; return spreadCount(m); });
show("map own null", function () { var m = new Map([[1, 2]]); Object.defineProperty(m, Symbol.iterator, {value: null}); return spreadCount(m); });
show("set own undefined", function () { var s = new Set([1]); Object.defineProperty(s, Symbol.iterator, {value: undefined}); return count(s); });
show("array own noncallable", function () { var a = [1, 2]; Object.defineProperty(a, Symbol.iterator, {value: 1}); return count(a); });
show("array own undefined array.from", function () { var a = [1, 2]; Object.defineProperty(a, Symbol.iterator, {value: undefined}); return Array.from(a).length; });
show("array own spread", function () { var a = [1, 2]; Object.defineProperty(a, Symbol.iterator, {value: 7}); return spreadCount(a); });
show("typed noncallable", function () { var t = new Uint8Array(2); t[Symbol.iterator] = 1; return count(t); });
show("typed plain", function () { return count(new Uint8Array(3)) + " " + spreadCount(new Uint8Array(2)); });
show("iterator noncallable", function () { var it = new Map([[1, 2]]).keys(); Object.defineProperty(it, Symbol.iterator, {value: 1}); return count(it); });
show("array iter plain", function () { return count([1, 2].values()) + " " + spreadCount(new Set([1, 2]).values()); });
show("proto delete", function () { var saved = Set.prototype[Symbol.iterator]; delete Set.prototype[Symbol.iterator]; try { return count(new Set([1])); } finally { Object.defineProperty(Set.prototype, Symbol.iterator, {value: saved, writable: true, configurable: true}); } });
show("proto restored", function () { return count(new Set([1, 2])); });
show("array proto delete", function () { var saved = Array.prototype[Symbol.iterator]; delete Array.prototype[Symbol.iterator]; try { return count([1]); } finally { Object.defineProperty(Array.prototype, Symbol.iterator, {value: saved, writable: true, configurable: true}); } });
show("array proto restored", function () { return count([1, 2, 3]); });
show("destructure", function () { var [a, b] = new Set([5, 6]); return a + b; });
show("destructure bad", function () { var m = new Set([5]); Object.defineProperty(m, Symbol.iterator, {value: 0}); var [a] = m; return a; });
show("array from bad", function () { var m = new Set([5]); Object.defineProperty(m, Symbol.iterator, {value: 0}); return Array.from(m).length; });
show("new set bad", function () { var s = new Set([5]); Object.defineProperty(s, Symbol.iterator, {value: 0}); return new Set(s).size; });
show("arguments", function () { return (function () { return count(arguments); })(1, 2, 3); });
show("arguments bad", function () { return (function () { arguments[Symbol.iterator] = 3; return count(arguments); })(1, 2, 3); });
show("set array bad", function () { var a = [1]; Object.defineProperty(a, Symbol.iterator, {value: 4}); return new Set(a).size; });
show("array from nullish", function () { var a = [1, 2]; Object.defineProperty(a, Symbol.iterator, {value: null}); return Array.from(a).length; });
show("set from nullish array", function () { var a = [1, 2]; Object.defineProperty(a, Symbol.iterator, {value: null}); return new Set(a).size; });
show("tostringtag in", function () { return (Symbol.toStringTag in new Map()) + " " + (Symbol.toStringTag in {}) + " " + (Symbol.iterator in []) + " " + (Symbol.iterator in {}); });
