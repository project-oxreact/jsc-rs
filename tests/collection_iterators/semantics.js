function show(r) { return r.done + ":" + r.value; }
function errOf(e) { return e.name + ": " + e.message; }
// delete everything mid-loop
var m = new Map([[1,"a"],[2,"b"],[3,"c"],[4,"d"]]); var seen = [];
for (var [k, v] of m) { seen.push(k + v); m.delete(k + 1); }
print(seen.join(), m.size);
// clear mid-loop then add
var s = new Set([1,2,3]); var out = [];
for (var x of s) { out.push(x); if (x === 1) { s.clear(); s.add(10); s.add(11); } }
print(out.join(), s.size);
// clear mid-loop with nothing added
var s3 = new Set([1,2,3]); var o3 = [];
for (var x of s3) { o3.push(x); s3.clear(); }
print(o3.join(), s3.size);
// growing during iteration, bounded by the loop
var g = new Set([0]); var cnt = 0;
for (var x of g) { cnt++; if (x < 50) g.add(x + 1); }
print(cnt, g.size);
// delete and re-add the current key
var r = new Set([1,2]); var rs = []; var times = 0;
for (var x of r) { rs.push(x); if (times++ < 3) { r.delete(x); r.add(x); } }
print(rs.join());
// nested loops over the same set
var n = new Set([1,2,3]); var pairs = [];
for (var a of n) for (var b of n) pairs.push(a * 10 + b);
print(pairs.join());
// break, continue
var bs = new Set([1,2,3,4,5]); var acc = 0;
for (var x of bs) { if (x === 2) continue; if (x === 4) break; acc += x; }
print(acc);
// exhausted iterators
var ex = new Set([1]).values(); for (var x of ex) {} print(show(ex.next()));
var ex2 = new Map([[1,2]]); var ei = ex2.entries(); ei.next(); ei.next(); ex2.set(3, 4); for (var q of ei) print("never"); print(show(ei.next()));
// resume a partly consumed iterator in for-of
var pc = new Set([1,2,3,4]).values(); pc.next(); var rest = []; for (var x of pc) rest.push(x); print(rest.join());
// destructuring
var [d1] = new Map([[1, 2]]).keys(); print(d1);
var [e1, e2, e3] = new Set([1, 2]); print(e1, e2, e3);
var [[k1, v1], [k2]] = new Map([[1, 2], [3, 4]]); print(k1, v1, k2);
var [, second] = new Set(["a", "b", "c"]); print(second);
var [h1, ...hr] = new Set([1,2,3]); print(h1, hr.join());
var [] = new Set([1]);
// iterator identity
var it = new Set([1]).values(); print(it === it, new Set().values() === new Set().values());
var s9 = new Set([1]); print(s9.keys() === s9.values(), s9.entries() === s9.entries());
// types of results
var res = new Map([["k", "v"]]).entries().next();
print(res.done, res.value.join(), Array.isArray(res.value), res.value.length);
var res2 = new Set([7]).entries().next(); print(res2.value.join(), res2.value[0] === res2.value[1]);
// iterator result is a fresh plain object each time
var s7 = new Set([1,2]).values(); var r1 = s7.next(); var r2 = s7.next(); print(r1 === r2, r1.value, r2.value);
// Array.from
print(Array.from(new Map([[1,2],[3,4]])).length, Array.from(new Map([[1,2],[3,4]]).values()).join(), Array.from(new Set("abca")).join(""));
var af = new Set([1,2,3]).values(); af.next(); print(Array.from(af).join(), Array.from(af).length);
print(Array.from(new Map()).length, Array.from(new Set().keys()).length);
var pairs2 = Array.from(new Map([["a", 1]])); print(pairs2[0][0], pairs2[0][1], Array.isArray(pairs2[0]));
print(Array.from(new Map([[1,2]]).entries())[0].join());
// constructors from iterators
print(new Set(new Map([[1,2],[3,4]]).keys()).size, new Map(new Map([[1,2]]).entries()).get(1), new Set(new Set([1,2]).values()).size);
var cm = new Map([[1,2]]); var cm2 = new Map(cm); cm.set(5, 6); print(cm2.size, cm.size);
print(new Map(new Set([[1,2]]).values()).get(1));
try { new Map(new Set([1]).values()); } catch (e) { print(errOf(e)); }
// errors
try { ({}).keys(); } catch (e) { print(errOf(e)); }
try { ({}).next(); } catch (e) { print(errOf(e)); }
try { new Set().next(); } catch (e) { print(errOf(e)); }
try { new Set().values().keys(); } catch (e) { print(errOf(e)); }
try { new Set().values().values(); } catch (e) { print(errOf(e)); }
try { var u; u.keys(); } catch (e) { print(errOf(e)); }
try { var nn = null; nn.next(); } catch (e) { print(errOf(e)); }
try { "x".values(); } catch (e) { print(errOf(e)); }
try { (5).entries(); } catch (e) { print(errOf(e)); }
// strings and objects in entries
var so = new Map(); var ob = {id: 1}; so.set("k", ob); so.set(ob, "v");
for (var [kk, vv] of so) print(typeof kk, typeof vv, kk === ob, vv === ob);
// keys/values/entries on the same map
var tri = new Map([["x", 1], ["y", 2]]);
var ks = [], vs = [], es = [];
for (var k of tri.keys()) ks.push(k); for (var v of tri.values()) vs.push(v); for (var e of tri.entries()) es.push(e.join("="));
print(ks.join(), vs.join(), es.join());
// a map iterator over a Map that changes between next calls
var live = new Map([[1, 1]]); var li = live.entries(); live.set(2, 2); var l1 = li.next().value; live.delete(2); live.set(3, 3);
print(l1.join(), li.next().value.join(), show(li.next()));
// Object.keys of an iterator, string conversion
print(Object.keys(new Set([1]).values()).length, String(new Map().entries()), "" + new Set().entries());
print(Object.getPrototypeOf(new Map().keys()) === Object.getPrototypeOf(new Map().entries()), Object.getPrototypeOf(new Set().values()) === Object.getPrototypeOf(new Map().values()));
