var big = new Map();
for (var i = 0; i < 3000; i++) { big.set("key" + i, i); }
var sum = 0;
for (var j = 0; j < 3000; j++) { sum += big.get("key" + j); }
print(big.size, sum, big.has("key2999"), big.has("key3000"));
var objs = new Map();
var keep = [];
for (var n = 0; n < 2000; n++) { var o = {id: n}; keep.push(o); objs.set(o, "v" + n); var junk = {x: [n, n + 1]}; }
var ok = true;
for (var m = 0; m < 2000; m++) { if (objs.get(keep[m]) !== "v" + m) ok = false; }
print(objs.size, ok);
var held = new Map();
for (var h = 0; h < 2000; h++) { held.set(h, {payload: "p" + h}); var junk2 = [h, h]; }
var good = true;
for (var g = 0; g < 2000; g++) { if (held.get(g).payload !== "p" + g) good = false; }
print(good);
var strs = new Set();
for (var t = 0; t < 2000; t++) { strs.add("s" + t); var junk3 = {a: t}; }
print(strs.size, strs.has("s0"), strs.has("s1999"), strs.has("s2000"));
var onlyHere = new Map();
for (var w = 0; w < 1500; w++) { onlyHere.set({k: w}, {v: [w, "x" + w]}); var junk4 = {z: [w]}; }
print(onlyHere.size);
var chain = new Map();
for (var c = 0; c < 1000; c++) { var inner = new Map(); inner.set("i", c); chain.set("m" + c, inner); var junk5 = new Set([c]); }
var all = true;
for (var d = 0; d < 1000; d++) { if (chain.get("m" + d).get("i") !== d) all = false; }
print(chain.size, all);
var churn = new Map();
for (var r = 0; r < 4000; r++) { churn.set("c" + (r % 50), {r: r}); churn.delete("c" + ((r + 25) % 50)); var junk6 = [r]; }
print(churn.size, churn.get("c" + (3999 % 50)).r);
var cyc = new Map();
for (var y = 0; y < 2000; y++) { var cm = new Map(); cm.set(cm, cm); cm.set("o", {cycle: cm}); }
print(cyc.size, cm.get(cm) === cm, cm.get("o").cycle === cm);
