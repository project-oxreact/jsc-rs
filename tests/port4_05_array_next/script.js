var log = [];
function run(name, f) {
  log = [];
  try { print(name, JSON.stringify(f()), log.join(), '|'); }
  catch (e) { print(name, 'threw', e.constructor.name, e.message, log.join(), '|'); }
}
function proxied(v) { return new Proxy(v, { get(t, k) { log.push(String(k)); return Reflect.get(t, k); } }); }
function drain(it) { var out = []; for (var i = 0; i < 5; i++) { var r = it.next(); out.push([r.value === undefined ? 'u' : r.value, r.done]); if (r.done) break; } out.push(it.next().done); return out; }
run('proxy values', () => drain(proxied([1, 2])[Symbol.iterator]()));
run('proxy keys', () => drain(Array.prototype.keys.call(proxied([1, 2]))));
run('proxy entries', () => drain(Array.prototype.entries.call(proxied(['a', 'b']))));
run('getter element', () => { var a = [1, 2]; Object.defineProperty(a, 0, { get() { log.push('get0'); return 7; } }); return drain(a.values()); });
run('getter entries', () => { var a = [1]; Object.defineProperty(a, 0, { get() { log.push('get0'); return 7; } }); return drain(a.entries()); });
run('getter keys', () => { var a = [1]; Object.defineProperty(a, 0, { get() { log.push('get0'); return 7; } }); return drain(a.keys()); });
run('array-like getters', () => drain(Array.prototype.values.call({ get length() { log.push('length'); return 2; }, get 0() { log.push('0'); return 'x'; }, 1: 'y' })));
run('object length', () => drain(Array.prototype.values.call({ length: proxied({ valueOf() { return 1; } }), 0: 'v' })));
run('length hooks', () => drain(Array.prototype.values.call(proxied({ length: { valueOf() { log.push('valueOf'); return 1.5; } }, 0: 'v', 1: 'w' }))));
run('negative length', () => drain(Array.prototype.values.call(proxied({ length: -3, 0: 'v' }))));
run('nan length', () => drain(Array.prototype.values.call(proxied({ length: 'abc', 0: 'v' }))));
run('throwing element', () => { var it = Array.prototype.values.call(proxied({ length: 2, get 0() { throw new RangeError('zero'); }, 1: 'after' })); var out = []; try { it.next(); } catch (e) { out.push(e.message); } out.push(it.next().value); return out; });
run('throwing length', () => { var n = 0; var it = Array.prototype.values.call({ get length() { if (!n++) throw new RangeError('len'); return 1; }, 0: 'z' }); var out = []; try { it.next(); } catch (e) { out.push(e.message); } out.push(it.next().value); return out; });
run('reentrant', () => { var it; var a = [1, 2, 3]; Object.defineProperty(a, 0, { get() { return it.next().value * 10; } }); it = a.values(); return [it.next().value, it.next().value]; });
run('next.call', () => { var it = Array.prototype.values.call(proxied([5])); var next = Object.getPrototypeOf([][Symbol.iterator]()).next; return [next.call(it).value, Reflect.apply(next, it, []).done, next.bind(it)().done]; });
run('shape', () => { var it = Array.prototype.values.call(proxied([5])); var r = it.next(); return [Object.keys(r), Object.getPrototypeOf(r) === Object.prototype]; });
run('for-of', () => { var out = []; for (var x of proxied([1, 2])) out.push(x); return out; });
