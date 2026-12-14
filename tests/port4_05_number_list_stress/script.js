function t(label, f) { try { print(label, String(f())); } catch (e) { print(label, 'throws', e.constructor.name, e.message); } }
var make = String.fromCodePoint;
function traced(target) { return new Proxy(target, { get(o, k) { print('get', String(k)); return o[k]; }, has(o, k) { print('has', String(k)); return k in o; } }); }
t('proxy array', () => make.apply(null, traced([65, 66])));
t('proxy array-like', () => make.apply(null, traced({ length: 2, 0: 67, 1: 68 })));
t('proxy of proxy', () => make.apply(null, new Proxy(new Proxy([69], {}), {})));
t('proxy trap throws', () => make.apply(null, new Proxy([65, 66], { get(o, k) { if (k === '1') throw new RangeError('trap'); print('get', k); return o[k]; } })));
t('revoked', () => { var r = Proxy.revocable([65], {}); r.revoke(); return make.apply(null, r.proxy); });
t('getter throws', () => make.apply(null, { length: 3, get 0() { print('g0'); return 65; }, get 1() { throw new TypeError('g1'); }, get 2() { print('never'); return 1; } }));
t('length throws', () => make.apply(null, { get length() { throw new TypeError('len'); } }));
t('length once', () => make.apply(null, { get length() { print('length'); return 2; }, 0: 70, 1: 71 }));
t('getter shrinks', () => { var a = [65, 66, 67]; Object.defineProperty(a, 0, { get() { a.length = 1; return 65; }, configurable: true }); return make.apply(null, a); });
t('getter grows', () => { var a = [65]; Object.defineProperty(a, 0, { get() { a.push(66); return 65; }, configurable: true }); return make.apply(null, a); });
t('coercion shrinks', () => { var a = [65, null, 67]; a[1] = { valueOf() { a.length = 0; print('cleared'); return 66; } }; return [make.apply(null, a), a.length]; });
t('coercion rewrites', () => { var a = [null, 66]; a[0] = { valueOf() { a[1] = 90; return 65; } }; return [make.apply(null, a), a[1]]; });
t('inherited setters', () => {
  for (var i = 0; i < 3; i++) Object.defineProperty(Array.prototype, i, { set() { print('setter ran'); }, get() { print('inherited get'); return 97; }, configurable: true });
  try { return [make.apply(null, { length: 3, 0: 65, 1: 66, 2: 67 }), make(68, 69), make.apply(null, { length: 2, 0: { valueOf() { return 70; } }, 1: 71 })]; }
  finally { for (var i = 0; i < 3; i++) delete Array.prototype[i]; }
});
t('inherited object setter', () => { Object.defineProperty(Object.prototype, 0, { set() { print('object setter'); }, configurable: true }); try { return make.apply(null, { length: 1, 0: 72 }); } finally { delete Object.prototype[0]; } });
t('spread', () => make(...[73, 74]));
t('spread hole', () => make(...[73, , 74]));
t('reflect', () => Reflect.apply(make, null, [75, 76]));
t('bound', () => make.bind(null, 77)(78));
t('call', () => make.call(null, 79, 80));
t('mixed late', () => make.apply(null, [65, 66, '67']));
t('bigint late', () => make.apply(null, [65, 1n]));
t('undefined late', () => make.apply(null, [65, undefined]));
t('max proxy', () => Math.max.apply(null, traced([1, 9])));
