// `test` with the realm's own `exec` matches without building the result array.
function t(label, f) { try { print(label, String(f())); } catch (e) { print(label, 'throws', e.constructor.name, e.message); } }
t('global', () => { var r = /a/g; return [r.test('aa'), r.lastIndex, r.test('aa'), r.lastIndex, r.test('aa'), r.lastIndex]; });
t('sticky miss', () => { var r = /a/y; r.lastIndex = 1; return [r.test('a'), r.lastIndex]; });
t('string lastIndex', () => { var r = /a/g; r.lastIndex = '1'; return [r.test('aa'), r.lastIndex]; });
t('object lastIndex', () => { var r = /a/; r.lastIndex = { valueOf() { print('valueOf'); return 0; } }; return [r.test('a'), typeof r.lastIndex]; });
t('frozen global', () => Object.freeze(/a/g).test('a'));
t('frozen plain', () => Object.freeze(/a/).test('a'));
t('legacy', () => { /(b)(c)/.test('abcd'); return [RegExp.$1, RegExp.$2, RegExp.lastMatch, RegExp.leftContext, RegExp.rightContext]; });
t('legacy miss', () => { /(z)/.test('abcd'); return RegExp.$1; });
t('subclass', () => { class R extends RegExp {} return [new R('a').test('a'), RegExp.lastMatch]; });
t('own exec', () => { var r = /a/; var n = 0; r.exec = function (s) { n++; return null; }; return [r.test('a'), n]; });
t('replaced exec', () => { var saved = RegExp.prototype.exec; RegExp.prototype.exec = function (s) { print('mine', s); return saved.call(this, s); }; try { return /a/.test('a'); } finally { RegExp.prototype.exec = saved; } });
t('getter once', () => { var r = /a/; var n = 0; Object.defineProperty(r, 'exec', { get() { n++; return RegExp.prototype.exec; } }); return [r.test('a'), n]; });
t('borrowed exec', () => RegExp.prototype.test.call({ exec: RegExp.prototype.exec }, 'a'));
t('other realm exec', () => { var g = $.createRealm().global; var r = /(q)/; r.exec = g.RegExp.prototype.exec; return [r.test('q'), RegExp.$1, g.RegExp.$1]; });
t('order', () => { var r = /a/; return r.test({ toString() { print('toString'); return 'a'; } }); });
