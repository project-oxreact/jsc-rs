// The largest BigInt. Adding one to it, or taking one from its negation, throws
// after the operand has already been converted.
var half = 1n << 1048575n;
var max = half - 1n + half;
function t(label, f) { try { print(label, String(f())); } catch (e) { print(label, 'escaped', e.constructor.name); } }
function box(v, log) { return { valueOf: function () { if (log) log.push('valueOf'); return v; } }; }
function name(v) { return typeof v === 'bigint' ? 'bigint' : typeof v === 'symbol' ? 'symbol' : typeof v; }
function fail(f) { try { f(); return 'no error'; } catch (e) { return e.constructor.name; } }

t('postfix inc', function () { var o = box(max), k = o, r = 'unset', e; try { r = o++; } catch (x) { e = x.constructor.name; } return [e, name(o), o === k, r]; });
t('prefix inc', function () { var o = box(max), k = o, r = 'unset', e; try { r = ++o; } catch (x) { e = x.constructor.name; } return [e, name(o), o === k, r]; });
t('postfix dec', function () { var o = box(-max), k = o, r = 'unset', e; try { r = o--; } catch (x) { e = x.constructor.name; } return [e, name(o), o === k, r]; });
t('prefix dec', function () { var o = box(-max), k = o, r = 'unset', e; try { r = --o; } catch (x) { e = x.constructor.name; } return [e, name(o), o === k, r]; });
t('statement', function () { var o = box(max), k = o; try { o++; } catch (x) { return [x.constructor.name, name(o), o === k]; } });
t('let and block', function () { let out = []; { let o = box(max); const k = o; try { o++; } catch (x) { out.push(x.constructor.name, o === k); } } return out; });
t('finally sees original', function () { var o = box(max), k = o, seen; try { try { o++; } finally { seen = o === k; } } catch (x) {} return seen; });
t('for update', function () { var k = box(max), n = 0, i; try { for (i = k; n < 2; i++) n++; } catch (x) { return [x.constructor.name, n, i === k]; } });
t('for let update', function () { var k = box(max), n = 0, seen = []; try { for (let i = k; n < 2; i++) { n++; seen.push(function () { return i === k; }); } } catch (x) { return [x.constructor.name, n, seen[0]()]; } });
t('converts once per attempt', function () { var log = [], o = box(max, log); try { o++; } catch (x) {} try { ++o; } catch (x) {} return [log.length, name(o)]; });
t('order', function () { var log = []; var o = { valueOf: function () { log.push('valueOf'); return max; } }; try { log.push('a', (log.push('before'), o++), log.push('after')); } catch (x) { log.push('catch', name(o)); } return log; });

t('valueOf reassigns then fails', function () { var o, other = { tag: 1 }; o = { valueOf: function () { o = other; return max; } }; try { o++; } catch (x) { return [x.constructor.name, o === other]; } });
t('valueOf reassigns then succeeds', function () { var o; o = { valueOf: function () { o = 100; return 1n; } }; var r = o++; return [r, o, name(o)]; });
t('valueOf throws', function () { var o = { valueOf: function () { throw new RangeError('v'); } }, k = o; try { o++; } catch (x) { return [x.constructor.name, o === k]; } });
t('valueOf gives symbol', function () { var o = box(Symbol()), k = o; try { o++; } catch (x) { return [x.constructor.name, o === k]; } });
t('no primitive', function () { var o = { valueOf: function () { return {}; }, toString: function () { return {}; } }, k = o; try { ++o; } catch (x) { return [x.constructor.name, o === k]; } });
t('toPrimitive', function () { var o = {}, k = o, hints = []; o[Symbol.toPrimitive] = function (h) { hints.push(h); return max; }; try { o++; } catch (x) { return [x.constructor.name, o === k, hints]; } });
t('toString', function () { var o = { valueOf: null, toString: function () { return '4'; } }; var r = o++; return [name(r), r, o]; });
t('reentry succeeds', function () { var depth = 0, o; o = { valueOf: function () { if (depth++ === 0) { var inner = o++; return inner * 10n; } return 2n; } }; var r = o++; return [r, o, depth]; });
t('reentry inner fails', function () { var depth = 0, o, k, seen; o = { valueOf: function () { if (depth++ === 0) { try { o++; } catch (x) { seen = [x.constructor.name, o === k]; } return 5n; } return max; } }; k = o; var r = o++; return [seen, r, o, depth]; });
t('reentry outer fails', function () { var depth = 0, o; o = { valueOf: function () { if (depth++ === 0) { o++; return max; } return 2n; } }; try { o++; } catch (x) { return [x.constructor.name, o, name(o), depth]; } });

t('captured read in valueOf', function () { var o, seen, k; function read() { return o; } o = { valueOf: function () { seen = read() === k; return max; } }; k = o; try { o++; } catch (x) {} return [seen, read() === k]; });
t('captured written by closure', function () { var o = box(max), k = o; var bump = function () { o++; }; try { bump(); } catch (x) { return [x.constructor.name, o === k]; } });
t('captured success', function () { var o = box(7n); function read() { return o; } var r = o++; return [r, read(), name(read())]; });
t('parameter', function () { return (function (o) { var k = o; try { o++; } catch (x) { return [x.constructor.name, o === k]; } })(box(max)); });
t('strict parameter', function () { return (function (o) { 'use strict'; var k = o; try { ++o; } catch (x) { return [x.constructor.name, o === k, arguments[0] === k]; } })(box(max)); });
t('mapped arguments', function () { return (function (o) { var k = o; try { o++; } catch (x) { return [x.constructor.name, o === k, arguments[0] === k]; } })(box(max)); });
t('function name', function () { function f() {} var k = f; f.valueOf = function () { return max; }; try { f++; } catch (x) { return [x.constructor.name, name(f), f === k]; } });
t('class name', function () { class C {} var k = C; C.valueOf = function () { return max; }; try { C++; } catch (x) { return [x.constructor.name, name(C), C === k]; } });
t('member', function () { var k = box(max), a = { x: k, 0: k }; var e1 = fail(function () { a.x++; }), e2 = fail(function () { ++a[0]; }); return [e1, a.x === k, e2, a[0] === k]; });
t('private field', function () { class P { #x = box(max); run() { var k = this.#x; try { this.#x++; } catch (x) { return [x.constructor.name, this.#x === k]; } } } return new P().run(); });
t('with', function () { var k = box(max), s = { o: k }; with (s) { try { o++; } catch (x) { return [x.constructor.name, s.o === k]; } } });
t('eval', function () { var o = box(max), k = o; try { eval('o++'); } catch (x) { return [x.constructor.name, o === k]; } });
t('generator', function () { function* g() { var o = box(max), k = o; try { o++; } catch (x) { yield [x.constructor.name, o === k]; } yield o === k; } var it = g(); return [it.next().value, it.next().value]; });

var top = box(max), topKept = top;
try { top++; } catch (x) { print('script var', x.constructor.name, top === topKept); }
let lexical = box(max); const lexicalKept = lexical;
try { ++lexical; } catch (x) { print('script let', x.constructor.name, lexical === lexicalKept); }
{ let inBlock = box(max); const kept = inBlock; try { inBlock++; } catch (x) { print('script block', x.constructor.name, inBlock === kept); } }

t('success values', function () { var a = box(3), b = box(3n), c = '4', d = null; var out = [a++, a, ++b, b, c--, c, d++, d]; return out.map(function (v) { return name(v) + ':' + v; }); });
