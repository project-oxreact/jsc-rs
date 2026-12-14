function run(label, f) { var out; try { out = String(f()); } catch (e) { out = 'THROW ' + e.constructor.name + ': ' + e.message; } print(label, '=>', out); }
var log = [];
var proto = new Proxy({ z: 1 }, { get(t, k, r) { log.push('get ' + String(k)); return Reflect.get(t, k, r); } });
function show(o) { var out = [Object.getPrototypeOf(o) === proto, o.z, log.join()]; log = []; return out; }
run('function', () => { function F() {} F.prototype = proto; return show(new F()); });
run('this inside', () => { function F() { this.seen = this.z; } F.prototype = proto; var o = new F(); return [o.seen].concat(show(o)); });
run('loop', () => { function F() {} F.prototype = proto; var last; for (var i = 0; i < 50; i++) last = new F(); return show(last); });
run('class extends', () => { function Base() {} Base.prototype = proto; class A extends Base { m() { return 2; } } return show(new A()); });
run('derived new.target', () => { function F() {} F.prototype = proto; class B {} return show(Reflect.construct(B, [], F)); });
run('bound', () => { function F() {} F.prototype = proto; return show(new (F.bind(null))()); });
run('reflect', () => { function F() {} F.prototype = proto; return show(Reflect.construct(F, [])); });
run('create', () => show(Object.create(proto)));
run('literal', () => show({ __proto__: proto }));
run('object ctor', () => { function F() {} F.prototype = proto; return show(Reflect.construct(Object, [], F)); });
run('array ctor', () => { function F() {} F.prototype = proto; var a = Reflect.construct(Array, [2], F); return [a.length, a.z]; });
run('map ctor', () => { function F() {} F.prototype = proto; var a = Reflect.construct(Map, [], F); return [a.z]; });
run('error ctor', () => { function F() {} F.prototype = proto; var a = Reflect.construct(Error, ['x'], F); return [a.z]; });
run('date ctor', () => { function F() {} F.prototype = proto; var a = Reflect.construct(Date, [0], F); return [a.z]; });
run('typed ctor', () => { function F() {} F.prototype = proto; var a = Reflect.construct(Uint8Array, [1], F); return [a.length, a.z]; });
run('instanceof', () => { function F() {} F.prototype = proto; return [new F() instanceof F]; });
function revoking() { var h = Proxy.revocable(function () {}, { get() { h.revoke(); } }); return h.proxy; }
run('revoked in prototype get', () => new (revoking())());
run('revoked reflect', () => Reflect.construct(function () {}, [], revoking()));
run('revoked error', () => Reflect.construct(Error, [], revoking()));
run('revoked map', () => Reflect.construct(Map, [], revoking()));
run('revoked array', () => Reflect.construct(Array, [], revoking()));
run('foreign array', () => { var other = createGlobalObject(); var NT = new other.Function(); NT.prototype = false; var a = Reflect.construct(Array, [1, 2], NT); return [a.length, Object.getPrototypeOf(a) === other.Array.prototype, a instanceof Array]; });
run('foreign array through proxy', () => { var a1 = createGlobalObject(), a2 = createGlobalObject(), a3 = createGlobalObject(); var NT = new a1.Function(); NT.prototype = false; var a = Reflect.construct(a3.Array, [], new a2.Proxy(NT, {})); return [a instanceof a1.Array, Object.getPrototypeOf(a) === a1.Array.prototype]; });
run('after', () => 1);
