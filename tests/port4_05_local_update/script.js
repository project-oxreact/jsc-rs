function t(label, f) { try { print(label, String(f())); } catch (e) { print(label, 'throws', e.constructor.name); } }
function show(v) { return typeof v + ':' + (typeof v === 'symbol' ? 's' : String(v)); }
t('primitives', function () { var out = []; [1, '5', 'x', true, null, undefined, 7n, -0].forEach(function (v) { var a = v, b = v, c = v, d = v; var p = a++; var q = b--; var r = ++c; var s = --d; out.push([show(p), show(a), show(q), show(b), show(r), show(c), show(s), show(d)].join(' ')); }); return out.join('|'); });
t('order', function () { var x = 1; var a = [x++ + ++x, x, x-- - --x, x]; var y = 1; a.push(++y + (y = 10), y); a.push(y++ + (y = 20), y); return a; });
t('valueOf once', function () { var n = 0, o = { valueOf() { n++; return 4; } }; var r = o++; return [n, show(r), show(o)]; });
t('valueOf prefix', function () { var n = 0, o = { valueOf() { n++; return 4n; } }; var r = ++o; return [n, show(r), show(o)]; });
t('valueOf writes', function () { var x; x = { valueOf() { x = 100; return 1; } }; var r = x++; return [r, x]; });
t('valueOf throws', function () { var o = { valueOf() { throw new RangeError('v'); } }, k = o; try { o++; } catch (e) { return [e.constructor.name, o === k]; } });
t('symbol', function () { var s = Symbol(); try { s++; } catch (e) { return [e.constructor.name, typeof s]; } });
t('dead zone', function () { x++; let x = 1; });
t('dead zone loop', function () { for (let i = i++; ; ) break; });
t('const', function () { const c = 1; try { c++; } catch (e) { return [e.constructor.name, c]; } });
t('closures', function () { var fs = []; for (let i = 0; i < 4; i++) { fs.push(function () { return i; }); i++; } return fs.map(function (f) { return f(); }); });
t('captured', function () { var x = 0; function read() { return x; } x++; ++x; return [x, read()]; });
t('mapped argument', function () { return (function (a) { a++; return [a, arguments[0]]; })(1); });
t('parameter', function () { return (function (a) { 'use strict'; var r = a++; return [r, a, arguments[0]]; })(1); });
t('with', function () { var o = { w: 1 }; var w = 9; with (o) { w++; } return [o.w, w]; });
t('eval', function () { var x = 1; eval('x++'); return x; });
t('early exit', function () { var seen = []; for (let i = 0, j = 10; i < 10; i++, j--) { if (i === 3) continue; if (i === 6) break; seen.push(i + ':' + j); } return seen; });
t('generator', function () { function* g() { var i = 0; while (i < 3) yield i++; return i; } var it = g(); return [it.next().value, it.next().value, it.next().value, it.next().value]; });
