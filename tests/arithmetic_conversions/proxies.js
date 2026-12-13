function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
function all(a, b) { return [a - b, a * b, a / b, a % b, a ** b].join(); }
show("proxy with valueOf", function () { return all(new Proxy({valueOf: function () { return 6; }}, {}), 4); });
show("proxy get trap order", function () { var log = []; var p = new Proxy({valueOf: function () { return 6; }}, {get: function (t, k, r) { log.push(typeof k == "symbol" ? k.toString() : k); return t[k]; }}); var r = p - 1; return r + " " + log.join(); });
show("proxy toPrimitive trap", function () { var p = new Proxy({}, {get: function (t, k) { return k == Symbol.toPrimitive ? function (h) { return h == "number" ? 5 : 0; } : undefined; }}); return all(p, 2); });
show("proxy both sides", function () { var log = []; function mk(n, v) { return new Proxy({}, {get: function (t, k) { if (k == "valueOf") { log.push(n); return function () { return v; }; } } }); } var r = mk("a", 6) / mk("b", 3); return r + " " + log.join(); });
show("proxy trap throws", function () { var p = new Proxy({}, {get: function () { throw new RangeError("trap"); }}); return p * 2; });
show("proxy of an array", function () { return all(new Proxy([7], {}), 2); });
show("proxy of a function hook", function () { var p = new Proxy({valueOf: new Proxy(function () { return 8; }, {})}, {}); return all(p, 2); });
show("revoked proxy", function () { var r = Proxy.revocable({}, {}); r.revoke(); return r.proxy - 1; });
show("proxy symbol", function () { var p = new Proxy({valueOf: function () { return Symbol(); }}, {}); return p % 2; });
