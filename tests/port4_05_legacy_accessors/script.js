function run(label, f) { var out; try { out = f(); out = typeof out === 'function' ? 'fn ' + out.name : String(out); } catch (e) { out = 'THROW ' + e.constructor.name + ': ' + e.message; } print(label, '=>', out, '|', log.join(), '|'); log = []; }
var log = [];
var traced = {
  getPrototypeOf(t) { log.push('gpo'); return Reflect.getPrototypeOf(t); },
  getOwnPropertyDescriptor(t, k) { log.push('gopd ' + String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
  defineProperty(t, k, d) { log.push('define ' + String(k) + ' ' + Object.keys(d).join('/') + ' ' + d.enumerable + d.configurable); return Reflect.defineProperty(t, k, d); },
};
var g = function g() { return 1; }, s = function s(v) {};
var base = {}; Object.defineProperty(base, 'x', { get: g, set: s, configurable: true }); base.d = 1;
run('define getter', () => { var p = new Proxy({}, traced); var r = p.__defineGetter__('a', g); return [r, p.a]; });
run('define setter', () => { var t = {}; var p = new Proxy(t, traced); p.__defineSetter__('a', s); return Object.getOwnPropertyDescriptor(t, 'a').set === s; });
run('define refused', () => new Proxy({}, { defineProperty() { return false; } }).__defineGetter__('a', g));
run('define throws', () => new Proxy({}, { defineProperty() { throw new URIError('d'); } }).__defineSetter__('a', s));
run('define bad function', () => new Proxy({}, traced).__defineGetter__('a', 1));
run('define untrapped', () => { var t = {}; new Proxy(t, {}).__defineGetter__('a', g); return t.a; });
run('define symbol', () => { var p = new Proxy({}, traced); p.__defineGetter__(Symbol('y'), g); return 1; });
run('define number', () => (5).__defineGetter__('a', g));
run('define arguments', () => (function (a) { arguments.__defineGetter__('0', g); return [a, arguments[0]]; })(7));
run('define frozen', () => Object.freeze({}).__defineGetter__('a', g));
run('lookup own', () => new Proxy(base, traced).__lookupGetter__('x'));
run('lookup own setter', () => new Proxy(base, traced).__lookupSetter__('x'));
run('lookup data', () => new Proxy(base, traced).__lookupGetter__('d'));
run('lookup missing', () => new Proxy({}, traced).__lookupGetter__('zz'));
run('lookup inherited through proxy', () => Object.create(new Proxy(base, traced)).__lookupGetter__('x'));
run('lookup behind proxy', () => new Proxy(Object.create(base), traced).__lookupSetter__('x'));
run('lookup own before proxy', () => { var o = Object.create(new Proxy({}, traced)); Object.defineProperty(o, 'x', { get: g }); return o.__lookupGetter__('x'); });
run('lookup gopd throws', () => new Proxy({}, { getOwnPropertyDescriptor() { throw new URIError('own'); } }).__lookupGetter__('x'));
run('lookup gpo throws', () => new Proxy({}, { getPrototypeOf() { throw new URIError('proto'); } }).__lookupSetter__('x'));
run('lookup revoked', () => { var r = Proxy.revocable({}, {}); r.revoke(); return r.proxy.__lookupGetter__('x'); });
run('lookup polluted get', () => { Object.prototype.get = g; try { return String(new Proxy({ d: 1 }, {}).__lookupGetter__('d')); } finally { delete Object.prototype.get; } });
run('lookup key hook', () => new Proxy(base, traced).__lookupGetter__({ toString() { log.push('toString'); return 'x'; } }));
run('lookup proxy of proxy', () => new Proxy(new Proxy(base, traced), traced).__lookupGetter__('x'));
run('lookup plain', () => [base.__lookupGetter__('x') === g, Object.create(base).__lookupSetter__('x') === s, ({}).__lookupGetter__('q'), (1).__lookupGetter__('__proto__').name, 'ab'.__lookupGetter__('length')]);
run('immutable Object.prototype', () => [Reflect.setPrototypeOf(Object.prototype, { __proto__: null }), Reflect.setPrototypeOf(Object.prototype, null), Object.getPrototypeOf(Object.prototype)]);
