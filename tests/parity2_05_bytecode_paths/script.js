function f() {
  var log = [];
  var a = [], i = 0, k = 2;
  a[i++] = i; a[k] = k++;
  log.push(a.join(), i, k);
  var x = {valueOf() { log.push("v"); return 5; }};
  var y = x++;
  log.push(x, y);
  var s = "7", t = s++; log.push(s, t, typeof t);
  var b = 10n, c = b--; log.push(b, c, ++b, b);
  var o = Object(3n), q = ++o; log.push(o, q);
  var u; u++; log.push(u);
  var d = 1.5; d++; --d; log.push(d + d++ + ++d);
  const e = 1; try { e++; } catch (z) { log.push(z.constructor.name, e); }
  try { let w = w++; } catch (z) { log.push(z.constructor.name); }
  var sym = Symbol(); try { sym++; } catch (z) { log.push(z.message, typeof sym); }
  var bad = {valueOf() { throw new Error("no"); }}, m = bad; try { m++; } catch (z) { log.push(z.message, m === bad); }
  var n; try { n[0] = 1; } catch (z) { log.push(z.message); }
  var j = 0; try { n[j++] = j; } catch (z) { log.push(z.message, j); }
  return log.join("|");
}
function g() {
  var a = [1], keep = a, n = 0;
  var key = {valueOf() { a = [2]; return 0; }, toString() { return this.valueOf(); }};
  var i = key;
  a[i++] = 9;
  return [a, keep, i].join("|");
}
function h() {
  var x = Object((1n << 1048575n) - 1n + (1n << 1048575n)), y = x;
  try { x++; } catch (z) { return [z.constructor.name, z.message, x === y]; }
  return [typeof x, x === y];
}
print(f()); print(g()); print(String(h()));
for (let pass = 0; pass < 3; pass++) print(f());
function u() {
  var out = [], a = [0];
  var x = {valueOf() { out.push("v"); return 5; }}; x++; out.push(x);
  var w = Object(3n); w++; out.push(w, typeof w);
  var p = Object("4"); p--; out.push(p);
  var s = "7"; s++; out.push(s);
  var sym = Symbol(); try { sym++; } catch (z) { out.push(z.constructor.name, z.message, typeof sym); }
  var bad = {valueOf() { throw new Error("no"); }}, m = bad; try { m++; } catch (z) { out.push(z.message, m === bad); }
  var big = Object((1n << 1048575n) - 1n + (1n << 1048575n)), keep = big;
  try { big++; } catch (z) { out.push(z.message, big === keep); }
  big--; out.push(typeof big);
  for (var k = {valueOf() { out.push("k"); return 0; }}; k < 2; k++) {}
  out.push(k);
  var n; n++; var t = true; t++; var z = null; z--; out.push(n, t, z);
  a.length = 0;
  return out.join("|");
}
print(u());
function lets() {
  var fs = [], sum = 0;
  for (let q = 0; q < 2; q++) for (let i = 0; i < 3; i++) { sum += i; }
  class C { x = 1; }
  return sum + "," + new C().x;
}
print(lets());

// Chains of comparisons jump past the remaining operands, in value position.
function chains(cu) {
  var seen = [], o = {valueOf() { seen.push("v"); return 3; }};
  var r = [cu === 1 || cu === 2 || cu === 3, cu !== 1 && cu !== 2 && cu !== 3,
    cu == 1 || cu == 2 || cu, cu != 1 && cu != 2 && !cu, o == 1 || o == 2 || o == 3,
    cu === 9 || cu === 8 || "none", cu !== 9 && cu !== 8 && "all"];
  r.push((cu === 1 || cu === 2) || (cu === 3 || cu === 4), seen.join(""));
  return String(r);
}
for (const cu of [0, 1, 3, 4, "1"]) print(chains(cu));

// A statement stores into a local array that nothing else can replace.
function stores(n) {
  var a = [], i = 0, key = "k";
  a[i++] = i; a[i++] = a; a[key] = i++; a[n] = n;
  var b = a[i++] = 7, c;
  c = (a[0] = b) === 7 || c;
  return [a.length, a[0], a[1] === a, a.k, a[n], b, c, i].join();
}
print(stores(9));
function closures() {
  var a = [1], keep = a;
  var key = {toString() { a = []; return "0"; }};
  a[key] = 2;
  var fns = [];
  for (let i = 0; i < 3; i++) fns.push(() => i);
  var n = 0, step = {valueOf() { n = 10; return 1; }}, s = step;
  s++;
  return [keep[0], a.length, fns.map((f) => f()), n, s].join();
}
print(closures());
function* gen() { var i = 0, a = []; while (i < 3) { a[i++] = yield i; } return a; }
var g = gen(); g.next(); g.next("a"); g.next("b"); print(JSON.stringify(g.next("c")));
for (var k of [[1, 2, 3]]) print(String.fromCharCode.apply(null, [72, 105]),
  String.fromCodePoint.apply(String, [128512]).length, String.fromCharCode(...k).length);
for (const bad of [[-1], [1.5], [0x110000], [NaN], ["x"]]) {
  try { String.fromCodePoint.apply(null, bad); print("no throw"); }
  catch (e) { print(e.constructor.name, e.message); }
}
var f = String.fromCharCode, p = String.fromCodePoint;
print(f(65, 66), p(67, 68), f({valueOf: () => 69}), p("70"));

// An arrow captures each iteration's binding, in every kind of function.
function arrows() {
  var out = [];
  for (let x of [1, 2]) out.push(() => x);
  for (let i = 0; i < 2; i++) out.push(() => i);
  for (const k in {p: 1, q: 2}) out.push(() => k);
  return out.map((f) => f()).join();
}
function* arrowGen() { for (let x of [3, 4]) yield () => x; }
async function arrowAsync() {
  var out = [];
  for await (const v of [5, 6]) { await 0; out.push(() => v); }
  return out.map((f) => f()).join();
}
print(arrows(), [...arrowGen()].map((f) => f()).join());
arrowAsync().then(print);

// A closure in an arrow, or one that writes a counter, keeps its own scope.
const nested = () => {
  const out = [];
  for (let n of ["a", "b"]) out.push({get [n]() { return n; }});
  return out.map((o) => Object.keys(o).map((k) => o[k]).join()).join();
};
function counter() {
  var n = 0, a = [], bump = () => n++;
  n++; bump(); n++; a[n] = n; a[bump()] = n++;
  return [n, a.length, String(a)].join("|");
}
print(nested(), counter());
