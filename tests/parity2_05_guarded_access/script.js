// Each block warms an access site, changes what the access must answer, and
// uses the same site again. Output is compared with the pinned native shell.
var out = [];
function log() { out.push(Array.prototype.join.call(arguments, " ") + " |"); }
function attempt(f) { try { return String(f()); } catch (e) { return e.constructor.name; } }

function getX(o) { return o.x; }
function setX(o, v) { o.x = v; return o.x; }
function getName(o) { return o.name; }
function getLength(o) { return o.length; }
function hasX(o) { return "x" in o; }
function strictSet(o, v) { "use strict"; o.x = v; return o.x; }
function warm(f, o, v) { for (var i = 0; i < 4; i++) f(o, v); }

(function invalidation() {
  var o = { x: 1, y: 2 };
  warm(getX, o);
  delete o.x;
  log("deleted", getX(o), hasX(o));
  o.x = 3;
  log("restored", getX(o), hasX(o));
  var hits = 0;
  Object.defineProperty(o, "x", { get: function () { hits++; return 4; }, configurable: true });
  log("accessor", getX(o), getX(o), hits, attempt(function () { return setX(o, 9); }));
  Object.defineProperty(o, "x", { value: 5, writable: false, configurable: true });
  log("readonly", setX(o, 9), attempt(function () { return strictSet(o, 9); }));
  var frozen = { x: 6 };
  warm(setX, frozen, 6);
  Object.freeze(frozen);
  log("frozen", setX(frozen, 7), attempt(function () { return strictSet(frozen, 7); }));
  var proto = { x: "inherited" };
  var child = Object.create(proto);
  log("proto", getX(child), getX(child));
  child.x = "own";
  log("shadowed", getX(child));
  delete child.x;
  Object.setPrototypeOf(child, { x: "other" });
  log("swapped", getX(child));
  var a = { x: 1 }, b = { y: 0, x: 2 }, c = { x: "c" };
  var seen = [];
  for (var i = 0; i < 9; i++) seen.push(getX([a, b, c][i % 3]));
  log("alternating", seen.join(""));
})();

// Receivers that share a shape with an ordinary object but answer otherwise.
(function exotics() {
  var plain = { x: 1, name: "plain", length: 7 };
  warm(getX, plain); warm(getName, plain); warm(getLength, plain); warm(hasX, plain);
  function fn(a, b) {}
  fn.x = "static";
  log("function", getX(fn), getName(fn), getLength(fn), hasX(fn));
  var bound = fn.bind(null, 1);
  bound.x = "bound";
  log("bound", getX(bound), getName(bound), getLength(bound));
  class K { static x = "k"; static m() {} }
  log("class", getX(K), getName(K), getLength(K), setX(K, "k2"), K.x);
  var trapped = [];
  var proxy = new Proxy({ x: 1 }, {
    get: function (t, k) { trapped.push("get " + String(k)); return "trap"; },
    set: function (t, k, v) { trapped.push("set " + String(k)); return true; },
    has: function (t, k) { trapped.push("has " + String(k)); return false; }
  });
  log("proxy", getX(proxy), setX(proxy, 2), hasX(proxy), trapped.join(","));
  var over = Object.create(proxy);
  log("proxy prototype", getX(over), hasX(over));
  (function () { log("arguments", getX(arguments), getLength(arguments), getName(arguments)); arguments.x = "a"; log("arguments own", getX(arguments)); })(1, 2);
  var view = new Uint8Array(3);
  view.x = "typed";
  log("typed", getX(view), getLength(view), setX(view, "t2"), getName(view));
  var text = new String("abcd");
  text.x = "wrapped";
  log("wrapper", getX(text), getLength(text), setX(text, "w2"));
  var list = [1, 2, 3];
  list.x = "array";
  log("array", getX(list), getLength(list), getName(list));
  log("primitive", getX(1), getLength("abc"), getName(true));
})();

// Own elements of arrays, and everything an element read must not skip.
(function elements() {
  function at(a, i) { return a[i]; }
  function put(a, i, v) { a[i] = v; return a[i]; }
  function strictPut(a, i, v) { "use strict"; a[i] = v; return a[i]; }
  var list = [10, 20, 30];
  warm(at, list, 1); warm(put, list, 1);
  log("element", at(list, 0), at(list, -0), at(list, "1"), at(list, 1.5), at(list, 3), at(list, 4294967295), at(list, 4294967294));
  var hits = 0;
  Object.defineProperty(Array.prototype, 3, { get: function () { hits++; return "proto"; }, set: function (v) { hits += 100; }, configurable: true });
  var holes = [1, 2, 3, , 5];
  log("hole", at(holes, 3), put(holes, 3, "x"), hits, holes.hasOwnProperty(3));
  delete Array.prototype[3];
  log("hole after", at(holes, 3), put(holes, 3, "y"), holes.length);
  Object.defineProperty(list, 0, { get: function () { hits++; return "getter"; }, set: function (v) { log("setter", v); }, configurable: true });
  log("accessor element", at(list, 0), put(list, 0, 5), hits);
  Object.defineProperty(list, 1, { writable: false });
  log("readonly element", put(list, 1, 99), attempt(function () { return strictPut(list, 1, 99); }));
  var frozen = Object.freeze([1]);
  log("frozen element", put(frozen, 0, 2), attempt(function () { return strictPut(frozen, 0, 2); }), put(frozen, 1, 3), frozen.length);
  var seen = [];
  var watched = new Proxy([7], { get: function (t, k) { seen.push(typeof k + " " + String(k)); return t[k]; },
                                 set: function (t, k, v) { seen.push("set " + typeof k + " " + String(k)); t[k] = v; return true; } });
  log("proxy array", at(watched, 0), put(watched, 0, 8), seen.join(","));
  var grow = [];
  for (var i = 0; i < 40; i++) put(grow, i, "s" + i);
  for (var r = 0; r < 200; r++) { put(grow, r % 40, "t" + (r % 40)); if (r % 50 == 0 && typeof gc == "function") gc(); }
  log("stored", grow.length, at(grow, 0), at(grow, 39));
  var plain = {};
  put(plain, 4294967295, "a"); put(plain, 1e21, "b"); put(plain, -0, "c"); put(plain, -1, "d"); put(plain, 2.5, "e");
  log("keys", Object.keys(plain).join(","));
})();

// Additions that a proxy on the chain observes, once a proxy exists.
(function chain() {
  var seen = [];
  var proto = new Proxy({}, { set: function (t, k, v, r) { seen.push(String(k)); return Reflect.set(t, k, v, r); } });
  var child = Object.create(proto);
  child.added = 1;
  var list = [];
  Object.setPrototypeOf(list, proto);
  list[5] = 2;
  log("observed", seen.join(","), child.hasOwnProperty("added"), list.hasOwnProperty(5));
})();

// Functions, arguments objects and wrappers answer every other name from their
// own slots, so they use the cache; the same sites first see plain objects.
(function specials() {
  function read(o) { return [typeof o.prototype, "caller" in o, "prototype" in o]; }
  function caller(o) { return attempt(function () { return typeof o.caller; }); }
  function callee(o) { return attempt(function () { return typeof o.callee; }); }
  function setPrototype(o, v) { o.prototype = v; return o.prototype === v; }
  function strictPrototype(o, v) { "use strict"; o.prototype = v; return o.prototype === v; }
  var like = { length: 0, name: "", prototype: 1, caller: 2, callee: 4 };
  warm(read, like); warm(caller, like); warm(callee, like); warm(setPrototype, like, 1);
  function sloppy() {}
  function strict() { "use strict"; }
  var arrow = () => 0;
  class K {}
  var computed = { ["c" + "d"]() {} }.cd;
  var all = [sloppy, strict, arrow, K, computed, sloppy.bind(null), Math.max, Array, function () {}];
  for (var i = 0; i < all.length; i++)
    for (var r = 0; r < 2; r++) log("fn", i, read(all[i]).join(), caller(all[i]), callee(all[i]));
  var made = {};
  log("replaced prototype", setPrototype(sloppy, made), Object.getPrototypeOf(new sloppy()) === made, strictPrototype(strict, made));
  log("class prototype", setPrototype(K, made), attempt(function () { return strictPrototype(K, made); }));
  log("computed name", computed.name, Object.keys(computed).length, computed.name);
  function args() { return arguments; }
  function strictArgs() { "use strict"; return arguments; }
  log("arguments callee", callee(args()), callee(strictArgs()), args(1, 2).length);
  function kind(o) { return o.constructor.name; }
  log("wrappers", kind(new Number(1)), kind(new Boolean(true)), kind(new String("s")), kind(Object(1n)), kind({}));
  function statics() { return [Array.prototype.length, Number.MAX_SAFE_INTEGER, Object.prototype === Object.getPrototypeOf({})].join(); }
  log("statics", statics(), statics());
})();

print(out.join("\n"));
