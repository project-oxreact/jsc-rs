function junk(n) { var a = []; for (var i = 0; i < n; i++) { a.push({x: [i, "s" + i]}); } return a.length; }
// a collection reachable only through its iterator
var it = new Set(["a" + 1, "b" + 2, {o: 1}]).values();
junk(30000);
var first = it.next().value, second = it.next().value, third = it.next().value;
print(first, second, third.o, it.next().done);
// a temporary map in a for-of header
var total = 0;
for (var [k, v] of new Map([["k" + 1, {n: 1}], ["k" + 2, {n: 2}], ["k" + 3, {n: 3}]])) { junk(1500); total += v.n; }
print(total);
// many strings stored by a loop that also allocates
var big = new Map();
for (var i = 0; i < 1500; i++) { big.set("key" + i, {id: i, tag: "t" + i}); }
var sum = 0, count = 0;
for (var [key, val] of big) { junk(2); sum += val.id; count += key.length > 3 ? 1 : 0; }
print(big.size, sum, count);
// iterator results survive collections
var results = [];
var si = new Set(); for (var j = 0; j < 800; j++) si.add("e" + j);
var vi = si.entries();
for (var step = 0; step < 800; step++) { var r = vi.next(); junk(3); results.push(r.value); }
var okAll = true;
for (var w = 0; w < 800; w++) { if (results[w][0] !== "e" + w || results[w][1] !== "e" + w) okAll = false; }
print(okAll, vi.next().done);
// destructured pairs
var good = 0;
for (var [a, b] of new Map([[1, "x" + 1], [2, "x" + 2]])) { junk(2000); if (b === "x" + a) good++; }
print(good);
// two iterators over one collection are independent
var c = new Set([1,2,3]); var i1 = c.values(), i2 = c.values();
i1.next(); i1.next(); junk(20000); print(i1.next().value, i2.next().value);
// dropped iterator and collection are garbage
for (var n = 0; n < 2000; n++) { var tmp = new Map([[n, n]]).entries(); tmp.next(); }
print("done");
// deep loop count
var mm = new Map(); for (var q = 0; q < 2000; q++) mm.set(q, q);
var s2 = 0; for (var [kq, vq] of mm) s2 += vq; print(s2);
var cyc = new Set(); cyc.add(cyc); for (var x of cyc) print(x === cyc);
var cm = new Map(); cm.set(cm, cm.values()); for (var [a1, b1] of cm) print(a1 === cm, typeof b1);
