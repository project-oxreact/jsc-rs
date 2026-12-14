var log = [];
function show() { print(log.join()); log = []; }
function logged(f) { return new Proxy(f, { get(t, k) { log.push('get ' + String(k)); return Reflect.get(t, k); } }); }
function run(name, f) { try { log.push(name + ' ' + f()); } catch (e) { log.push(name + ' threw ' + e.constructor.name + ' ' + e.message); } show(); }
run('trapped', () => { var F = function () {}; var p = Reflect.construct(Promise, [function () { log.push('exec'); }], logged(F)); return Object.getPrototypeOf(p) === F.prototype; });
run('trapless', () => { var F = function () {}; var p = Reflect.construct(Promise, [function () { log.push('exec'); }], new Proxy(F, {})); return Object.getPrototypeOf(p) === F.prototype; });
run('getter', () => { var f = function () {}.bind(); Object.defineProperty(f, 'prototype', { get() { log.push('prototype'); return Array.prototype; } }); var p = Reflect.construct(Promise, [function () { log.push('exec'); }], f); return Object.getPrototypeOf(p) === Array.prototype; });
run('subclass proxy', () => { class A extends Promise {} var p = Reflect.construct(Promise, [function (r) { r(1); }], logged(A)); return p instanceof A; });
run('throwing', () => { var f = function () {}.bind(); Object.defineProperty(f, 'prototype', { get() { throw new RangeError('no'); } }); return Reflect.construct(Promise, [function () { log.push('exec'); }], f); });
run('revoked in get', () => { var r = Proxy.revocable(function () {}, { get(t, k) { r.revoke(); return undefined; } }); return Reflect.construct(Promise, [function () { log.push('exec'); }], r.proxy); });
run('revoked before', () => { var r = Proxy.revocable(function () {}, {}); r.revoke(); return Reflect.construct(Promise, [function () {}], r.proxy); });
run('not object', () => { var p = Reflect.construct(Promise, [function () {}], logged(Object.assign(function () {}, {}))); return Object.getPrototypeOf(p) !== Promise.prototype; });
run('undefined prototype', () => { var other = createGlobalObject(); var F = new other.Function(); F.prototype = 0; var p = Reflect.construct(Promise, [function () {}], logged(F)); return Object.getPrototypeOf(p) === other.Promise.prototype; });
run('bad executor first', () => Reflect.construct(Promise, [1], logged(function () {})));
run('resolves', () => { var F = function () {}; F.prototype = Promise.prototype; Reflect.construct(Promise, [function (r) { r('value'); }], new Proxy(F, { get(t, k) { return Reflect.get(t, k); } })).then(v => print('resolved', v)); return 'queued'; });
