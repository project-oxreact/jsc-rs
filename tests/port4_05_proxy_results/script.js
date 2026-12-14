var log = [];
function logged(v, tag) {
  return new Proxy(v, {
    has(t, k) { log.push(tag + ' has ' + String(k)); return Reflect.has(t, k); },
    get(t, k) { log.push(tag + ' get ' + String(k)); return Reflect.get(t, k); },
  });
}
function run(name, f) {
  log = [];
  try { print(name, JSON.stringify(f()), log.join(), '|'); }
  catch (e) { print(name, 'threw', e.constructor.name, e.message, log.join(), '|'); }
}
var full = { value: 1, writable: true, enumerable: true, configurable: true };
function gopd(result, target) {
  return new Proxy(target || { a: 1 }, { getOwnPropertyDescriptor() { return result; } });
}
run('proxy descriptor', () => Object.getOwnPropertyDescriptor(gopd(logged(full, 'd')), 'a'));
run('getter descriptor', () => Object.getOwnPropertyDescriptor(gopd({ get value() { log.push('value'); return 2; }, configurable: true }), 'a'));
run('inherited getter', () => Reflect.getOwnPropertyDescriptor(gopd(Object.create({ get enumerable() { log.push('enumerable'); return 1; }, configurable: true })), 'a'));
run('proxy prototype', () => Object.getOwnPropertyDescriptor(gopd(Object.create(logged({ configurable: true, value: 3 }, 'p'))), 'a'));
run('throwing getter', () => Object.getOwnPropertyDescriptor(gopd({ get value() { throw new RangeError('boom'); } }), 'a'));
run('mixed descriptor', () => Object.getOwnPropertyDescriptor(gopd(logged({ value: 1, get: function () {} }, 'm')), 'a'));
run('bad getter', () => Object.getOwnPropertyDescriptor(gopd(logged({ get: 1 }, 'g')), 'a'));
run('invariant', () => Object.getOwnPropertyDescriptor(gopd(logged({ configurable: false }, 'i'), {}), 'a'));
run('accessor result', () => { var d = Object.getOwnPropertyDescriptor(gopd(logged({ get: function () { return 9; }, configurable: true }, 'a')), 'a'); return [typeof d.get, d.set === undefined, d.configurable, d.enumerable]; });
run('keys filter', () => Object.keys(gopd(logged(full, 'k'))));
run('nested target', () => Object.getOwnPropertyDescriptor(new Proxy(gopd(logged(full, 't')), { getOwnPropertyDescriptor() { return { get value() { log.push('outer'); return 1; }, writable: true, enumerable: true, configurable: true }; } }), 'a'));
run('set through', () => { var p = new Proxy({ a: 1 }, { getOwnPropertyDescriptor(t, k) { return logged(Reflect.getOwnPropertyDescriptor(t, k), 's'); } }); p.a = 5; return p.a; });
function keys(list) { return new Proxy({ x: 1 }, { ownKeys() { return list; }, getOwnPropertyDescriptor() { return full; } }); }
run('getter element', () => Object.keys(keys({ length: 1, get 0() { log.push('0'); return 'a'; } })));
run('getter length', () => Reflect.ownKeys(keys({ get length() { log.push('length'); return 1; }, 0: 'x' })));
run('object length', () => Reflect.ownKeys(keys({ length: { valueOf() { log.push('valueOf'); return 1; } }, 0: 'x' })));
run('proxy list', () => Object.getOwnPropertyNames(keys(logged(['x', 'y'], 'l'))));
run('function list', () => { var f = function (p, q) {}; f[0] = 'm'; f[1] = 'n'; return Reflect.ownKeys(keys(f)); });
run('non-string element', () => Reflect.ownKeys(keys({ length: 2, 0: 'a', get 1() { return 5; } })));
run('duplicate', () => Reflect.ownKeys(keys(logged(['x', 'x'], 'u'))));
run('huge missing', () => Reflect.ownKeys(keys({ length: 1e9, 0: 'a' })));
run('array getter', () => { var a = ['a']; Object.defineProperty(a, 0, { get() { return 'z'; }, configurable: true }); return Reflect.ownKeys(keys(a)); });
run('wrapping handler', () => {
  var hp = new Proxy({}, { get(t, k) { return (...a) => { log.push(k); var item = Reflect[k](...a); return typeof item === 'object' && item ? new Proxy(item, hp) : item; }; } });
  var p = new Proxy({ a: 1, b: 2 }, hp);
  return [Object.getOwnPropertyDescriptor(p, 'a'), Object.keys(p)];
});
run('target order', () => {
  var t = new Proxy({ a: 1 }, { getOwnPropertyDescriptor(t, k) { log.push('target gOPD'); return Reflect.getOwnPropertyDescriptor(t, k); }, isExtensible(t) { log.push('target isExtensible'); return Reflect.isExtensible(t); } });
  var p = new Proxy(t, { getOwnPropertyDescriptor() { log.push('trap'); return logged(full, 'o'); } });
  return Object.getOwnPropertyDescriptor(p, 'a');
});
run('many', () => { var p = keys(logged(['x'], 'n')); for (var i = 0; i < 300; i++) { Object.keys(p); log.length = 0; } return i; });
