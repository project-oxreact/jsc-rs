function t(label, f) { try { print(label, String(f())); } catch (e) { print(label, 'throws', e.constructor.name, e.message); } }
t('numbers', () => [65, 65.9, -1, 65601, NaN, Infinity, -0].map(v => String.fromCharCode(v).charCodeAt(0)));
t('coercion', () => String.fromCharCode({ valueOf() { print('valueOf'); return 66; } }));
t('string', () => String.fromCharCode('67'));
t('symbol', () => String.fromCharCode(Symbol()));
t('bigint', () => String.fromCharCode(1n));
t('assigns', () => { var x = 68; return String.fromCharCode(x++) + x; });
t('override', () => { var s = String.fromCharCode; String.fromCharCode = function (a) { return 'mine ' + a + (this === String); }; try { return String.fromCharCode(1); } finally { String.fromCharCode = s; } });
t('replaced during argument', () => { var s = String.fromCharCode; try { return String.fromCharCode((String.fromCharCode = () => 'late', 69)); } finally { String.fromCharCode = s; } });
t('shadowed', () => { var String = { fromCharCode: n => 'local ' + n }; return String.fromCharCode(2); });
t('not callable', () => { var s = String.fromCharCode; String.fromCharCode = 1; try { return String.fromCharCode(1); } finally { String.fromCharCode = s; } });
t('other realm', () => { var s = String.fromCharCode; String.fromCharCode = $.createRealm().global.String.fromCharCode; try { return String.fromCharCode(70); } finally { String.fromCharCode = s; } });
t('pair', () => [String.fromCharCode(72, 105), String.fromCharCode(65601, -1).length]);
t('pair order', () => String.fromCharCode({ valueOf() { print('first'); return 72; } }, { valueOf() { print('second'); return 105; } }));
t('pair mixed', () => String.fromCharCode(72, { valueOf() { print('mixed'); return 105; } }));
t('pair second throws', () => String.fromCharCode({ valueOf() { print('ran'); return 1; } }, Symbol()));
t('pair override', () => { var s = String.fromCharCode; String.fromCharCode = (a, b) => 'mine ' + a + b; try { return String.fromCharCode(1, 2); } finally { String.fromCharCode = s; } });
t('pair evaluation', () => { var x = 70; return String.fromCharCode(x++, x++) + x; });
