// RegExp.prototype.test as a function value, then the Uint8Array codecs and function names.
(function () {
function t(label, f) { try { var v = f(); print(label, typeof v, String(v)); } catch (e) { print(label, 'throws', e.constructor.name, e.message); } }
t('test generic', () => test.call({ exec() { return null; } }, 'a'));
t('test generic obj', () => test.call({ exec(s) { print('exec', s); return {}; } }, 5));
t('test bad result', () => test.call({ exec() { return 1; } }, 'a'));
t('test no exec', () => test.call({}, 'a'));
t('test proto', () => test.call(RegExp.prototype, 'a'));
for (const v of [1, 'a', undefined, null, true]) t('test this ' + v, () => test.call(v, 'a'));
t('test order', () => test.call({ get exec() { print('get exec'); return () => null; } }, { toString() { print('toString'); return 'x'; } }));
t('test no arg', () => /undefined/.test());
var test = RegExp.prototype.test;
t('meta', () => [test.name, test.length, typeof /a/.test, /a/.test === test, test.hasOwnProperty('prototype'), Object.keys(RegExp.prototype).length]);
t('inline', () => [/a+/.test('caaat'), /b/.test(), /undefined/.test()]);
t('sticky', () => { var r = /a/y; return [r.test('aa'), r.lastIndex, r.test('aa'), r.lastIndex, r.test('aa'), r.lastIndex]; });
t('own override', () => { var r = /a/; r.test = () => 'own'; return r.test('a'); });
t('own exec', () => { var r = /a/; r.exec = () => null; return r.test('a'); });
t('subclass', () => { class R extends RegExp { test(s) { return 'sub ' + super.test(s); } } class P extends RegExp {} return [new R('a').test('a'), new P('a').test('a')]; });
t('bound', () => ['a', 'b'].map(test.bind(/a/)));
t('optional', () => [/a/.test?.('a'), /a/.exec?.('a')[0]]);
t('spread', () => /a/.test(...['a']));
t('other realm', () => { var g = $.createRealm().global; var r = g.eval('/a/'); return [r.test('a'), test.call(r, 'a'), g.RegExp.prototype.test === test]; });
t('proxy', () => test.call(new Proxy(/a/, { get(t, k) { print('get', String(k)); var v = Reflect.get(t, k); return typeof v === 'function' ? v.bind(t) : v; } }), 'a'));
t('replaced', () => { var saved = RegExp.prototype.test; RegExp.prototype.test = function (s) { return 'mine ' + s; }; var v = /a/.test('q'); RegExp.prototype.test = saved; return v; });
t('deleted exec', () => { var saved = RegExp.prototype.exec; delete RegExp.prototype.exec; try { return /a/.exec('a'); } finally { RegExp.prototype.exec = saved; } });
t('deleted', () => { delete RegExp.prototype.test; return /a/.test('a'); });
})();
(function () {
function t(label, f) { try { var v = f(); print(label, String(v)); } catch (e) { print(label, 'throws', e.constructor.name, e.message); } }
t('toHex', () => new Uint8Array([1,255]).toHex());
t('toBase64', () => new Uint8Array([1,2,3,4]).toBase64({ alphabet: 'base64url', omitPadding: true }));
t('fromHex', () => Uint8Array.fromHex('01ff'));
t('fromBase64', () => Uint8Array.fromBase64('AQID', { lastChunkHandling: 'strict' }));
t('setFromHex', () => JSON.stringify(new Uint8Array(3).setFromHex('0102')));
t('setFromBase64', () => JSON.stringify(new Uint8Array(3).setFromBase64('AQID')));
t('this', () => new Uint8Array(1).toHex.call([1]));
for (const [h, n] of [[Uint8Array, 'fromHex'], [Uint8Array, 'fromBase64'], [Uint8Array.prototype, 'toHex'], [Uint8Array.prototype, 'toBase64'], [Uint8Array.prototype, 'setFromHex'], [Uint8Array.prototype, 'setFromBase64']]) {
  const d = Object.getOwnPropertyDescriptor(h, n);
  t(n + ' meta', () => [d.writable, d.enumerable, d.configurable, d.value.name, d.value.length, Object.getPrototypeOf(d.value) === Function.prototype]);
}
for (const n of ['toHex', 'toBase64', 'setFromHex', 'setFromBase64']) {
  for (const v of [undefined, 1, {}, new Int8Array(1)]) t(n + ' on ' + String(v), () => Uint8Array.prototype[n].call(v, 'AA'));
}
t('borrowed', () => Uint8Array.prototype.toHex.call(new Uint8Array([9])));
t('static no this', () => [Uint8Array.fromHex.call(null, '0a'), Uint8Array.fromBase64.call(1, 'AQ==')]);
t('arg types', () => Uint8Array.fromHex(12));
t('arg types64', () => Uint8Array.fromBase64());
t('set arg', () => new Uint8Array(1).setFromHex(1));
t('odd', () => Uint8Array.fromHex('a'));
t('bad', () => Uint8Array.fromBase64('!!!!'));
t('data options', () => Uint8Array.fromBase64('AQID', { alphabet: 'base64url', lastChunkHandling: 'loose' }));
t('new', () => new (Uint8Array.fromHex)('00'));
t('override', () => { var u = new Uint8Array(1); u.toHex = () => 'own'; return u.toHex(); });
t('other realm', () => { var g = $.createRealm().global; var u = new g.Uint8Array([7]); return [u.toHex(), Uint8Array.prototype.toHex.call(u), g.Uint8Array.fromHex('01') instanceof g.Uint8Array]; });
t('deleted', () => { delete Uint8Array.prototype.toHex; return new Uint8Array(1).toHex(); });
var R = RegExp;
for (const n of ['input', '$_', 'lastMatch', '$&', '$1', '$9', "$'", 'leftContext']) {
  const d = Object.getOwnPropertyDescriptor(R, n);
  t(n, () => [d.get.name, d.get.length, d.set && d.set.name, d.set && d.set.length]);
}
for (const n of ['toString', 'valueOf']) {
  const f = Symbol.prototype[n];
  t('Symbol ' + n, () => [f.name, f.length, Object.getPrototypeOf(f) === Function.prototype, typeof f.call, Object.getOwnPropertyNames(f).sort()]);
}
})();
(function () {
  function t(label, f) { try { var v = f(); print(label, String(v)); } catch (e) { print(label, 'throws', e.constructor.name); } }
  // Receivers that only lack the method must still report it as not callable.
  t('plain test', () => ({}).test('x'));
  t('string test', () => 'a'.test('x'));
  t('buffer toHex', () => new ArrayBuffer(1).toHex());
  t('literal toBase64', () => 'ab'.toBase64());
  t('int8 setFromHex', () => new Int8Array(1).setFromHex('00'));
})();
