function show(r) { return r.done + ":" + r.value; }
var m = new Map([[1,"a"],[2,"b"],[3,"c"]]);
var it = m.keys();
print(show(it.next()), show(it.next()));
m.delete(3); m.set(4, "d");
print(show(it.next()), show(it.next()), show(it.next()));
m.set(5, "e"); print(show(it.next()));
var s = new Set([1,2,3]);
var si = s.values(); si.next(); s.clear(); s.add(9); print(show(si.next()), show(si.next()));
var out = [];
var s2 = new Set([1,2,3]);
for (var x of s2) { out.push(x); if (x === 1) { s2.delete(2); s2.add(4); } if (x === 3) s2.delete(1), s2.add(1); }
print(out.join());
var m2 = new Map([[1,1]]); var n = 0;
for (var e of m2) { if (n++ < 3) { m2.delete(1); m2.set(1, n); } }
print(n, m2.get(1));
var m3 = new Map([[1,2],[3,4]]);
for (var [k, v] of m3) print(k, v);
var [a, b] = new Set(["x", "y", "z"]); print(a, b);
var [c, ...rest] = new Map([[1,2],[3,4]]); print(c.join(), rest.length, rest[0].join(), rest[0][1]);
print(Array.from(new Set([3,1,3])).join(), Array.from(new Map([[1,2]])).join(), Array.from(new Map([[1,2]]).values()).join(), Array.from(m.keys()).join());
print(String(m.keys()), String(s.entries()), "" + m.values());
print(Object.getPrototypeOf(m.keys()) === Object.getPrototypeOf(m.values()), Object.getPrototypeOf(m.keys()) === Object.getPrototypeOf(s.keys()));
var e1 = new Set([5]).entries().next(); print(e1.value.length, e1.value[0], e1.value[1], e1.done);
var mm = new Map([[7,8]]).entries().next(); print(mm.value[0], mm.value[1]);
var fin = new Set().values(); print(show(fin.next()), show(fin.next()));
var ex = new Set([1]); var xi = ex.values(); xi.next(); xi.next(); ex.add(2); print(show(xi.next()));
var r = new Set([1]).values().next(); print(Object.keys(r).join(), typeof r.value, r.done);
var d = new Set([1]).values().next(); d = new Set().values().next(); print(Object.keys(d).join(), d.value, d.done);
for (var q of m.keys()) print("k", q);
var ii = s2.values(); for (var q of ii) { break; } print(show(ii.next()));
var shared = new Set([1,2,3]).values(); for (var z of shared) { break; } print(show(shared.next()));
print(new Set(new Map([[1,2]]).keys()).size, new Map(new Map([[1,2]]).entries()).get(1), new Set(new Set([1,2]).values()).size);
var sets = new Set([1,2]); var sit = sets.keys(); print(show(sit.next()));
var big = new Map(); for (var i=0;i<5;i++) big.set(i,i*i); var tot=0; for (var [k2,v2] of big) tot += v2; print(tot);
