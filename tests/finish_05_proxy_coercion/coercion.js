var log = [];
function show(label, f) { log = []; var r; try { var v = f(); r = typeof v + " " + String(v); } catch (e) { r = "THROW " + e.constructor.name + ": " + e.message; } print(label, "=>", r + (log.length ? " [" + log.join() + "]" : "")); }
var handler = {};
for (let trap of ["get", "set", "has", "getPrototypeOf", "ownKeys", "getOwnPropertyDescriptor", "defineProperty"]) handler[trap] = function (...a) { log.push(trap + (typeof a[1] === "symbol" || typeof a[1] === "string" ? ":" + String(a[1]) : "")); return Reflect[trap](...a); };
function logged(target) { return new Proxy(target, handler); }
var ops = [["add", p => p + 1], ["radd", p => 1 + p], ["template", p => `${p}`], ["sub", p => p - 1], ["rdiv", p => 2 / p], ["pow", p => p ** 2], ["and", p => 2 & p], ["not", p => ~p], ["shl", p => p << 1], ["eq", p => p == "x"], ["eqs", p => p == "[object Object]"], ["req", p => "x" == p], ["ne", p => p != 1], ["gt", p => "x" > p], ["lt", p => p < "x"], ["le", p => p <= p], ["neg", p => -p], ["plus", p => +p], ["inc", p => { p++; return p; }], ["dec", p => { var q = --p; return q; }], ["compound", p => { p += "!"; return p; }], ["str", p => String(p)], ["concat", p => "".concat(p)], ["key", p => ({ "[object Object]": 1 })[p]]];
var subjects = {
  empty: () => new Proxy({}, {}),
  logged: () => logged({}),
  loggedHooks: () => logged({ valueOf() { log.push("valueOf"); return 6; }, toString() { log.push("toString"); return "s"; } }),
  objectHooks: () => logged({ valueOf() { log.push("valueOf"); return {}; }, toString() { log.push("toString"); return {}; } }),
  throwingValueOf: () => logged({ valueOf() { log.push("valueOf"); throw new RangeError("boom"); } }),
  throwingToPrimitive: () => logged({ [Symbol.toPrimitive]() { log.push("toPrimitive"); throw new SyntaxError("tp"); } }),
  throwingGetTrap: () => new Proxy({}, { get(t, k) { log.push("get " + String(k)); throw new EvalError("trap"); } }),
  revoked: () => { var r = Proxy.revocable({}, {}); r.revoke(); return r.proxy; },
  revokedInHook: () => { var r = Proxy.revocable({ valueOf() { log.push("valueOf"); r.revoke(); return {}; } }, {}); return r.proxy; },
  array: () => new Proxy([1, 2], {}),
  nested: () => new Proxy(new Proxy({}, {}), {}),
  nullProto: () => new Proxy(Object.create(null), {}),
  date: () => new Proxy(new Date(0), {}),
  func: () => new Proxy(function f() {}, {}),
  klass: () => new Proxy(class K {}, {}),
  tagged: () => new Proxy({ [Symbol.toStringTag]: "Tag" }, {}),
  number: () => new Proxy(new Number(3), {}),
  string: () => new Proxy(new String("x"), {}),
};
for (var s in subjects) for (var [n, op] of ops) show(s + " " + n, () => op(subjects[s]()));
