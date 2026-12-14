function t(label, f) { try { print(label, String(f())); } catch (e) { print(label, 'throws', e.constructor.name, e.message); } }
function units(s) { var out = []; for (var i = 0; i < s.length; i++) out.push(s.charCodeAt(i).toString(16)); return out.join(); }
t('surrogates', () => units(String.fromCodePoint.apply(null, [0x41, 0xD800, 0xDC00, 0x10000, 0x10FFFF, -0])));
t('empty', () => String.fromCodePoint.apply(null, []).length);
t('large', () => { var a = []; for (var i = 0; i < 5000; i++) a[i] = 0x1F600; return String.fromCodePoint.apply(null, a).length; });
t('range first', () => String.fromCodePoint.apply(null, [65, 0x110000, -1]));
t('fraction', () => String.fromCodePoint.apply(null, [65, 1.5]));
t('nan', () => String.fromCodePoint.apply(null, [NaN]));
t('hole', () => String.fromCodePoint.apply(null, [65, , 66]));
t('hole getter', () => { Object.defineProperty(Array.prototype, 1, { get() { print('proto get'); return 67; }, configurable: true }); try { return String.fromCodePoint.apply(null, [65, , 66]); } finally { delete Array.prototype[1]; } });
t('getter order', () => { var a = { length: 3, get 0() { print('g0'); return 65; }, get 1() { print('g1'); return 66; }, get 2() { print('g2'); return 67; } }; return String.fromCodePoint.apply(null, a); });
t('coercion order', () => String.fromCodePoint.apply(null, [65, { valueOf() { print('v1'); return 66; } }, { valueOf() { print('v2'); return 67; } }]));
t('range before coercion', () => String.fromCodePoint.apply(null, [-1, { valueOf() { print('never'); return 1; } }]));
t('coercion throws', () => String.fromCodePoint.apply(null, [65, Symbol(), -1]));
t('direct call', () => String.fromCodePoint(72, 105));
t('override', () => { var s = String.fromCodePoint; String.fromCodePoint = function () { return 'mine ' + arguments.length; }; try { return String.fromCodePoint.apply(null, [1, 2]); } finally { String.fromCodePoint = s; } });
t('charCode list', () => units(String.fromCharCode.apply(null, [65601, -1, 65.9, NaN])));
t('max min', () => [Math.max.apply(null, [1, NaN]), 1 / Math.max.apply(null, [-0, 0]), 1 / Math.min.apply(null, [0, -0]), Math.hypot.apply(null, [3, 4])]);
