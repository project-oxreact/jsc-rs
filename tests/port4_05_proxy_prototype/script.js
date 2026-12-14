var log = [];
var handler = { get(t, k, r) { log.push('get:' + String(k)); return Reflect.get(t, k, r); }, has(t, k) { log.push('has:' + String(k)); return Reflect.has(t, k); }, set(t, k, v, r) { log.push('set:' + String(k)); return Reflect.set(t, k, v, r); }, getPrototypeOf(t) { log.push('gpo'); return Reflect.getPrototypeOf(t); } };
function show(v) { return v === undefined ? 'undefined' : typeof v === 'object' ? JSON.stringify(v) : String(v); }
function run(label, f) { log = []; var out; try { out = show(f()); } catch (e) { out = 'THROW ' + e.constructor.name + ': ' + e.message; } print(label, '=>', out, '|', log.join(), '|'); }
function arr(extra) { var proto = Object.create(Array.prototype); proto[1] = 'p1'; proto[5] = 'p5'; var a = [0, , 2]; Object.setPrototypeOf(a, new Proxy(proto, handler)); return a; }
function obj() { return Object.setPrototypeOf({own: 1}, new Proxy({inherited: 2}, handler)); }
run('obj get', () => [obj().own, obj().inherited, obj().none]);
run('obj in', () => ['own' in obj(), 'inherited' in obj(), 'none' in obj()]);
run('obj set', () => { var o = obj(); o.fresh = 3; o.inherited = 4; return o; });
run('obj keys', () => Object.keys(obj()));
run('obj forin', () => { var r = []; for (var k in obj()) r.push(k); return r; });
run('obj getProto', () => Object.getPrototypeOf(obj()).inherited);
run('obj isPrototypeOf', () => Object.prototype.isPrototypeOf(obj()));
run('obj instanceof', () => obj() instanceof Object);
run('obj json', () => JSON.stringify(obj()));
run('hole get', () => arr()[1]);
run('out of range', () => arr()[5]);
run('length', () => arr().length);
run('in hole', () => [1 in arr(), 3 in arr()]);
run('join', () => arr().join());
run('indexOf', () => arr().indexOf('p1'));
run('includes', () => arr().includes('p1'));
run('forEach', () => { var r = []; arr().forEach(v => r.push(v)); return r; });
run('map', () => arr().map(v => v));
run('slice', () => arr().slice());
run('concat', () => [].concat(arr()));
run('spread', () => [...arr()]);
run('forof', () => { var r = []; for (var v of arr()) r.push(String(v)); return r; });
run('push', () => { var a = arr(); a.push(9); return a; });
run('hole store', () => { var a = arr(); a[1] = 'x'; return a; });
run('reverse', () => arr().reverse());
run('sort', () => arr().sort());
run('isArray', () => Array.isArray(arr()));
run('__proto__ assign', () => { var o = {}; o.__proto__ = new Proxy({z: 8}, handler); return o.z; });
run('__proto__ literal', () => ({__proto__: new Proxy({z: 8}, handler)}).z);
run('reflect', () => { var o = {}; return [Reflect.setPrototypeOf(o, new Proxy({z: 8}, handler)), o.z]; });
run('proxy of proxy proto', () => { var p = new Proxy({}, {}); Object.setPrototypeOf(p, new Proxy({z: 7}, handler)); return p.z; });
run('null proto via proxy', () => { var p = new Proxy({}, {}); p.__proto__ = null; return Object.getPrototypeOf(p); });
run('cycle through proxy', () => { var o = {}; var p = new Proxy(Object.create(o), {}); Object.setPrototypeOf(o, p); return 'ok'; });
run('non extensible', () => Object.setPrototypeOf(Object.preventExtensions({}), new Proxy({}, {})));
run('global', () => { Object.setPrototypeOf(Array.prototype, new Proxy(Object.prototype, {})); var r = [[1].length, [1].zzz, [2, 3].join(), [1, 2].indexOf(2), 'toString' in []]; Object.setPrototypeOf(Array.prototype, Object.prototype); return r; });

// Element writes that are absent on an array or arguments object reach the set trap.
var writes = { set(t, k, v, r) { log.push('set:' + String(k)); return true; } };
function over(object) { Object.setPrototypeOf(object, new Proxy({}, writes)); return object; }
run('array element', () => { var a = over(new Array(1)); a[0] = 1; a[5] = 2; a.named = 3; return Object.keys(a); });
run('array strict', () => { 'use strict'; var a = over(new Array(1)); a[0] = 1; return Object.keys(a); });
run('array reflect', () => { var a = over(new Array(1)); return [Reflect.set(a, 0, 1), Object.keys(a)]; });
run('array loop', () => { var a = over(new Array(3)); for (var i = 0; i < 3; i++) a[i] = i; return Object.keys(a); });
run('arguments element', () => { var g = over((function () { return arguments; })()); g[0] = 1; return Object.keys(g); });
run('new proto accessor', () => { var p = new Proxy({}, {}); return [p.__proto__ === Object.prototype, Reflect.get(p, '__proto__') === Object.prototype, Reflect.set(p, '__proto__', null), Object.getPrototypeOf(p)]; });
run('proto accessor trapped', () => { var p = new Proxy({}, { setPrototypeOf(t, v) { log.push('spo'); return Reflect.setPrototypeOf(t, v); }, getPrototypeOf(t) { log.push('gpo'); return Reflect.getPrototypeOf(t); } }); p.__proto__ = null; return p.__proto__; });
