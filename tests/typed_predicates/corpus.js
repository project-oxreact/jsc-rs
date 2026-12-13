// Programs for the typed array predicate differential tests. Every line is independent and
// prints what the pinned native shell prints; tests/typed_predicates.rs compares both shells with
// it and with its recorded output, corpus.golden.
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int8Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint16Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Int32Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Uint32Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float16Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.every(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array(0); var n = 0; var r = a.every(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.some(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array(0); var n = 0; var r = a.some(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.find(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array(0); var n = 0; var r = a.find(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array(0); var n = 0; var r = a.findIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLast(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array(0); var n = 0; var r = a.findLast(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return true }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return false }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x > 3 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 0 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return i === 5 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x % 2 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return x === 7 }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o === a }); print(r, typeof r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i + ":" + x + ":" + (o === a)); return i === 2 }); print(r, seen.join(), seen.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return false }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var seen = []; var r = a.findLastIndex(function (x, i, o) { seen.push(i); return true }); print(r, seen.join()) } catch (e) { print(e) }
try { var a = new Float64Array(0); var n = 0; var r = a.findLastIndex(function () { n++; return true }); print(r, n) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return 0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return -0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return NaN }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return '' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return '0' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return 'a' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return null }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return undefined }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return [] }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return {} }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return 0.5 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return true }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.every(function () { return false }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return 0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return -0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return NaN }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return '' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return '0' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return 'a' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return null }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return undefined }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return [] }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return {} }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return 0.5 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return true }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.some(function () { return false }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return 0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return -0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return NaN }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return '' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return '0' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return 'a' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return null }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return undefined }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return [] }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return {} }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return 0.5 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return true }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.find(function () { return false }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return 0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return -0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return NaN }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return '' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return '0' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return 'a' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return null }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return undefined }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return [] }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return {} }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return 0.5 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return true }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function () { return false }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return 0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return -0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return NaN }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return '' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return '0' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return 'a' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return null }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return undefined }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return [] }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return {} }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return 0.5 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return true }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function () { return false }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return 0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return -0 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return NaN }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return '' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return '0' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return 'a' }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return null }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return undefined }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return [] }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return {} }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return 0.5 }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return true }); print(r) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function () { return false }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.every(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.every(function (x) { "use strict"; seen.push(String(this)); return false }); a.every(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; a.every(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.every() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.every(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.every(function (x, i) { out.push(a.every(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.every(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.every(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.every(function (x) { return b.every(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.every(pred), a.every(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.every(x => x > 1), a.every((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 2, 3); a.set([7, 8, 9]); var seen = []; var r = a.every(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.every(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.every(function () { n++ }) } catch (e) { print(e) } try { a.every(1) } catch (e) { print(e) } try { a.every() } catch (e) { print(e) } print(n); rb.resize(16); print(a.every(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.some(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.some(function (x) { "use strict"; seen.push(String(this)); return false }); a.some(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; a.some(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.some() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.some(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.some(function (x, i) { out.push(a.some(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.some(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.some(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.some(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.some(pred), a.some(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.some(x => x > 1), a.some((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 2, 3); a.set([7, 8, 9]); var seen = []; var r = a.some(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.some(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.some(function () { n++ }) } catch (e) { print(e) } try { a.some(1) } catch (e) { print(e) } try { a.some() } catch (e) { print(e) } print(n); rb.resize(16); print(a.some(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.find(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.find(function (x) { "use strict"; seen.push(String(this)); return false }); a.find(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; a.find(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.find() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.find(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.find(function (x, i) { out.push(a.find(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.find(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.find(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.find(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.find(pred), a.find(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.find(x => x > 1), a.find((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 2, 3); a.set([7, 8, 9]); var seen = []; var r = a.find(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.find(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.find(function () { n++ }) } catch (e) { print(e) } try { a.find(1) } catch (e) { print(e) } try { a.find() } catch (e) { print(e) } print(n); rb.resize(16); print(a.find(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findIndex(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findIndex(function (x) { "use strict"; seen.push(String(this)); return false }); a.findIndex(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findIndex(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findIndex() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findIndex(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findIndex(function (x, i) { out.push(a.findIndex(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findIndex(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findIndex(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findIndex(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findIndex(pred), a.findIndex(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findIndex(x => x > 1), a.findIndex((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 2, 3); a.set([7, 8, 9]); var seen = []; var r = a.findIndex(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findIndex(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findIndex(function () { n++ }) } catch (e) { print(e) } try { a.findIndex(1) } catch (e) { print(e) } try { a.findIndex() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findIndex(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLast(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLast(function (x) { "use strict"; seen.push(String(this)); return false }); a.findLast(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findLast(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLast() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findLast(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findLast(function (x, i) { out.push(a.findLast(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findLast(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findLast(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findLast(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findLast(pred), a.findLast(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findLast(x => x > 1), a.findLast((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 2, 3); a.set([7, 8, 9]); var seen = []; var r = a.findLast(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findLast(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findLast(function () { n++ }) } catch (e) { print(e) } try { a.findLast(1) } catch (e) { print(e) } try { a.findLast() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findLast(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLastIndex(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLastIndex(function (x) { "use strict"; seen.push(String(this)); return false }); a.findLastIndex(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findLastIndex(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findLastIndex(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findLastIndex(function (x, i) { out.push(a.findLastIndex(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findLastIndex(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findLastIndex(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findLastIndex(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findLastIndex(pred), a.findLastIndex(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findLastIndex(x => x > 1), a.findLastIndex((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 2, 3); a.set([7, 8, 9]); var seen = []; var r = a.findLastIndex(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findLastIndex(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findLastIndex(function () { n++ }) } catch (e) { print(e) } try { a.findLastIndex(1) } catch (e) { print(e) } try { a.findLastIndex() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findLastIndex(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.every(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.every(function (x) { "use strict"; seen.push(String(this)); return false }); a.every(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; a.every(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.every() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.every(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.every(function (x, i) { out.push(a.every(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.every(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.every(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.every(function (x) { return b.every(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.every(pred), a.every(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.every(x => x > 1), a.every((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 4, 3); a.set([7, 8, 9]); var seen = []; var r = a.every(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.every(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.every(function () { n++ }) } catch (e) { print(e) } try { a.every(1) } catch (e) { print(e) } try { a.every() } catch (e) { print(e) } print(n); rb.resize(16); print(a.every(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.some(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.some(function (x) { "use strict"; seen.push(String(this)); return false }); a.some(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; a.some(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.some() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.some(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.some(function (x, i) { out.push(a.some(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.some(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.some(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.some(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.some(pred), a.some(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.some(x => x > 1), a.some((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 4, 3); a.set([7, 8, 9]); var seen = []; var r = a.some(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.some(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.some(function () { n++ }) } catch (e) { print(e) } try { a.some(1) } catch (e) { print(e) } try { a.some() } catch (e) { print(e) } print(n); rb.resize(16); print(a.some(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.find(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.find(function (x) { "use strict"; seen.push(String(this)); return false }); a.find(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; a.find(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.find() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.find(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.find(function (x, i) { out.push(a.find(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.find(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.find(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.find(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.find(pred), a.find(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.find(x => x > 1), a.find((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 4, 3); a.set([7, 8, 9]); var seen = []; var r = a.find(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.find(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.find(function () { n++ }) } catch (e) { print(e) } try { a.find(1) } catch (e) { print(e) } try { a.find() } catch (e) { print(e) } print(n); rb.resize(16); print(a.find(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findIndex(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findIndex(function (x) { "use strict"; seen.push(String(this)); return false }); a.findIndex(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findIndex(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findIndex() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findIndex(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findIndex(function (x, i) { out.push(a.findIndex(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findIndex(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findIndex(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findIndex(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findIndex(pred), a.findIndex(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findIndex(x => x > 1), a.findIndex((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 4, 3); a.set([7, 8, 9]); var seen = []; var r = a.findIndex(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findIndex(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findIndex(function () { n++ }) } catch (e) { print(e) } try { a.findIndex(1) } catch (e) { print(e) } try { a.findIndex() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findIndex(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLast(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLast(function (x) { "use strict"; seen.push(String(this)); return false }); a.findLast(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findLast(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLast() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findLast(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findLast(function (x, i) { out.push(a.findLast(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findLast(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findLast(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findLast(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findLast(pred), a.findLast(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findLast(x => x > 1), a.findLast((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 4, 3); a.set([7, 8, 9]); var seen = []; var r = a.findLast(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findLast(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findLast(function () { n++ }) } catch (e) { print(e) } try { a.findLast(1) } catch (e) { print(e) } try { a.findLast() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findLast(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLastIndex(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLastIndex(function (x) { "use strict"; seen.push(String(this)); return false }); a.findLastIndex(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findLastIndex(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findLastIndex(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findLastIndex(function (x, i) { out.push(a.findLastIndex(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findLastIndex(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findLastIndex(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findLastIndex(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findLastIndex(pred), a.findLastIndex(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findLastIndex(x => x > 1), a.findLastIndex((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 4, 3); a.set([7, 8, 9]); var seen = []; var r = a.findLastIndex(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findLastIndex(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findLastIndex(function () { n++ }) } catch (e) { print(e) } try { a.findLastIndex(1) } catch (e) { print(e) } try { a.findLastIndex() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findLastIndex(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.every(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.every(function (x) { "use strict"; seen.push(String(this)); return false }); a.every(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; a.every(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.every() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.every(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.every(function (x, i) { out.push(a.every(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.every(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.every(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.every(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.every(function (x) { return b.every(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.every(pred), a.every(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.every(x => x > 1), a.every((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 8, 3); a.set([7, 8, 9]); var seen = []; var r = a.every(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.every(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.every(function () { n++ }) } catch (e) { print(e) } try { a.every(1) } catch (e) { print(e) } try { a.every() } catch (e) { print(e) } print(n); rb.resize(16); print(a.every(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.some(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.some(function (x) { "use strict"; seen.push(String(this)); return false }); a.some(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; a.some(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.some() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.some(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.some(function (x, i) { out.push(a.some(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.some(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.some(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.some(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.some(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.some(pred), a.some(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.some(x => x > 1), a.some((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 8, 3); a.set([7, 8, 9]); var seen = []; var r = a.some(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.some(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.some(function () { n++ }) } catch (e) { print(e) } try { a.some(1) } catch (e) { print(e) } try { a.some() } catch (e) { print(e) } print(n); rb.resize(16); print(a.some(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.find(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.find(function (x) { "use strict"; seen.push(String(this)); return false }); a.find(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; a.find(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.find() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.find(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.find(function (x, i) { out.push(a.find(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.find(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.find(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.find(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.find(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.find(pred), a.find(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.find(x => x > 1), a.find((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 8, 3); a.set([7, 8, 9]); var seen = []; var r = a.find(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.find(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.find(function () { n++ }) } catch (e) { print(e) } try { a.find(1) } catch (e) { print(e) } try { a.find() } catch (e) { print(e) } print(n); rb.resize(16); print(a.find(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findIndex(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findIndex(function (x) { "use strict"; seen.push(String(this)); return false }); a.findIndex(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findIndex(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findIndex() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findIndex(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findIndex(function (x, i) { out.push(a.findIndex(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findIndex(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findIndex(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findIndex(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findIndex(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findIndex(pred), a.findIndex(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findIndex(x => x > 1), a.findIndex((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 8, 3); a.set([7, 8, 9]); var seen = []; var r = a.findIndex(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findIndex(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findIndex(function () { n++ }) } catch (e) { print(e) } try { a.findIndex(1) } catch (e) { print(e) } try { a.findIndex() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findIndex(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLast(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLast(function (x) { "use strict"; seen.push(String(this)); return false }); a.findLast(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findLast(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLast() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findLast(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findLast(function (x, i) { out.push(a.findLast(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findLast(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findLast(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLast(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findLast(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findLast(pred), a.findLast(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findLast(x => x > 1), a.findLast((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 8, 3); a.set([7, 8, 9]); var seen = []; var r = a.findLast(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findLast(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findLast(function () { n++ }) } catch (e) { print(e) } try { a.findLast(1) } catch (e) { print(e) } try { a.findLast() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findLast(function () { n++; return true }), n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { o[i] = 99; return i === 2 || i === 3 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { o[(i + 1) % 6] = 40; return x > 30 }); print(r, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLastIndex(function (x) { seen.push(typeof this + (this && this.k)); return false }, {k: 7}); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var seen = []; a.findLastIndex(function (x) { "use strict"; seen.push(String(this)); return false }); a.findLastIndex(function (x) { "use strict"; seen.push(String(this)); return false }, null); print(seen.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; a.findLastIndex(function () { n++; return false }, 1, 2, 3); print(n) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(undefined) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(null) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(1) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex('f') } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(true) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex({}) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex([]) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex(new Uint8Array(1)) } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); try { a.findLastIndex() } catch (e) { print(e) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var n = 0; try { a.findLastIndex(function (x, i) { n++; if (i === 1 || i === 4) throw new Error("e" + x) }) } catch (e) { print(e.message, n) } finally { print("done", n) } } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var out = []; var r = a.findLastIndex(function (x, i) { out.push(a.findLastIndex(function (y, j) { return y > x })); return i === 1 }); print(r, out.join()) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var depth = 0, max = 0; function walk(arr) { return arr.findLastIndex(function (x, i) { if (depth < 3) { depth++; max = Math.max(max, depth); walk(arr); depth-- } return false }) } var r = walk(a); print(r, max, depth) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var s = a.subarray(1, 4); var r = a.findLastIndex(function (x, i) { return s.some(function (y) { return y === x }) && i > 1 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i) { return a.filter(function (y) { return y === x }).length === 1 && x > 2 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var r = a.findLastIndex(function (x, i, o) { return o.map(function (y) { return y * 2 })[i] > 6 }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); var b = [10, 20, 30]; var r = a.findLastIndex(function (x) { return b.some(function (y) { return y === x * 10 }) }); print(r) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6]); function pred(x) { return x > 3 } print(a.findLastIndex(pred), a.findLastIndex(pred, 5)) } catch (e) { print(e) }
try { var a = new Float64Array([3, 1, 2]); print(a.findLastIndex(x => x > 1), a.findLastIndex((x, i) => i === 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(64); var a = new Float64Array(b, 8, 3); a.set([7, 8, 9]); var seen = []; var r = a.findLastIndex(function (x, i) { seen.push(x); return x === 8 }); print(r, seen.join()) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(4, {maxByteLength: 64}); var a = new Float64Array(rb); var n = 0; a.findLastIndex(function (x, i) { n++; if (i === 0) rb.resize(32); return false }); print(n, a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float64Array(rb, 8, 1); rb.resize(4); var n = 0; try { a.findLastIndex(function () { n++ }) } catch (e) { print(e) } try { a.findLastIndex(1) } catch (e) { print(e) } try { a.findLastIndex() } catch (e) { print(e) } print(n); rb.resize(16); print(a.findLastIndex(function () { n++; return true }), n) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.every(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(2); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.every(function (x, i) { if (i === 0) rb.resize(8); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.some(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(2); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.some(function (x, i) { if (i === 0) rb.resize(8); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.find(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(2); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.find(function (x, i) { if (i === 0) rb.resize(8); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findIndex(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(2); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(8); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findLast(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(2); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(8); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 0, 8); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb, 1); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findLastIndex(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(2); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Uint8Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(8); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.every(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.every(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(8); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.every(function (x, i) { if (i === 0) rb.resize(32); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.some(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.some(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(8); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.some(function (x, i) { if (i === 0) rb.resize(32); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.find(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.find(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(8); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.find(function (x, i) { if (i === 0) rb.resize(32); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findIndex(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(8); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findIndex(function (x, i) { if (i === 0) rb.resize(32); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLast(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findLast(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(8); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findLast(function (x, i) { if (i === 0) rb.resize(32); return i >= 2 }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(0); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(3); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 0, 2); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb, 4); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var seen = []; var r = a.findLastIndex(function (x, i) { if (i === 3) rb.resize(12); seen.push(x); return false }); print(r, seen.join(), a.length) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findLastIndex(function (x, i) { if (i === 1 || i === a.length - 1) rb.resize(8); return x === undefined }); print(r) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 32}); var a = new Float32Array(rb); for (var i = 0; i < a.length; ++i) a[i] = i + 1; var r = a.findLastIndex(function (x, i) { if (i === 0) rb.resize(32); return i >= 2 }); print(r) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).every(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).every(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).every()) } catch (e) { print(e) }
try { print(({}).every(function () {})) } catch (e) { print(e) }
try { print('abc'.every(function () {})) } catch (e) { print(e) }
try { print([1, 2, 3].every(function (x) { return x > 1 }), [].every(function () { return true }), [1, , 3].every(function (x, i) { return i === 1 })) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).some(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).some(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).some()) } catch (e) { print(e) }
try { print(({}).some(function () {})) } catch (e) { print(e) }
try { print('abc'.some(function () {})) } catch (e) { print(e) }
try { print([1, 2, 3].some(function (x) { return x > 1 }), [].some(function () { return true }), [1, , 3].some(function (x, i) { return i === 1 })) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).find(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).find(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).find()) } catch (e) { print(e) }
try { print(({}).find(function () {})) } catch (e) { print(e) }
try { print('abc'.find(function () {})) } catch (e) { print(e) }
try { print([1, 2, 3].find(function (x) { return x > 1 }), [].find(function () { return true }), [1, , 3].find(function (x, i) { return i === 1 })) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).findIndex(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).findIndex(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).findIndex()) } catch (e) { print(e) }
try { print(({}).findIndex(function () {})) } catch (e) { print(e) }
try { print('abc'.findIndex(function () {})) } catch (e) { print(e) }
try { print([1, 2, 3].findIndex(function (x) { return x > 1 }), [].findIndex(function () { return true }), [1, , 3].findIndex(function (x, i) { return i === 1 })) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).findLast(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).findLast(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).findLast()) } catch (e) { print(e) }
try { print(({}).findLast(function () {})) } catch (e) { print(e) }
try { print('abc'.findLast(function () {})) } catch (e) { print(e) }
try { print([1, 2, 3].findLast(function (x) { return x > 1 }), [].findLast(function () { return true }), [1, , 3].findLast(function (x, i) { return i === 1 })) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).findLastIndex(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).findLastIndex(function () {})) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).findLastIndex()) } catch (e) { print(e) }
try { print(({}).findLastIndex(function () {})) } catch (e) { print(e) }
try { print('abc'.findLastIndex(function () {})) } catch (e) { print(e) }
try { print([1, 2, 3].findLastIndex(function (x) { return x > 1 }), [].findLastIndex(function () { return true }), [1, , 3].findLastIndex(function (x, i) { return i === 1 })) } catch (e) { print(e) }
