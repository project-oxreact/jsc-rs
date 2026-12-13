// Programs for the WebAssembly.Instance prototype differential tests: its exports accessor as a
// function object, receiver checks, other realms, calls through call and apply, and subclasses,
// own properties and prototypes that replace it. The part before the marker defines the helpers;
// every test after it is independent and prints what the pinned native shell prints.
// tests/wasm_instance_prototype_vm.rs compares this engine with the recorded output (the .golden
// file next to it) and, ignored, with the live native shell.
function t(l,f){try{print(l,'=>',''+f());}catch(e){print(l,'!!',e.name+': '+e.message);}}
var I = WebAssembly.Instance.prototype;
var ied = Object.getOwnPropertyDescriptor(I,'exports'), iget = ied.get;
var o = createGlobalObject(), oi = o.WebAssembly.Instance.prototype, oiget = Object.getOwnPropertyDescriptor(oi,'exports').get;
var SEVEN = new Uint8Array([0,97,115,109,1,0,0,0,1,5,1,96,0,1,127,3,2,1,0,7,9,1,5,115,101,118,101,110,0,0,10,6,1,4,0,65,7,11]);
var inst = new WebAssembly.Instance(new WebAssembly.Module(SEVEN));
function mk(){ return new WebAssembly.Instance(new WebAssembly.Module(SEVEN)) }
// ---- tests ----
t('call apply', function(){ return iget.call(inst) === inst.exports && Reflect.apply(iget, inst, []) === inst.exports && iget.apply(inst, [1, 2]) === inst.exports });
t('extracted', function(){ var g = iget; return typeof g.call(mk()).seven });
t('extracted plain call', function(){ return iget() });
t('bind', function(){ return iget.bind(inst)() === inst.exports });
t('bad receivers', function(){ return [undefined, null, 1, 'x', {}, [], I, Object.create(inst), new WebAssembly.Module(SEVEN), new WebAssembly.Memory({initial:0})].map(function(v){ try { iget.call(v); return 'ok' } catch (e) { return e.name } }).join() });
t('bad message', function(){ try { iget.call(7) } catch (e) { return e.message } });
t('own override', function(){ var x = mk(); Object.defineProperty(x, 'exports', { value: 'mine' }); return x.exports + ':' + typeof iget.call(x).seven });
t('own override accessor', function(){ var x = mk(); Object.defineProperty(x, 'exports', { get(){ return 'acc' + typeof iget.call(this).seven } }); return x.exports });
t('own assign', function(){ var x = mk(); x.exports = 5; return typeof x.exports });
t('own assign strict', function(){ 'use strict'; var x = mk(); x.exports = 5 });
t('own define then delete', function(){ var x = mk(); Object.defineProperty(x, 'exports', { value: 1, configurable: true }); delete x.exports; return typeof x.exports.seven });
t('proto override', function(){ var d = Object.getOwnPropertyDescriptor(I, 'exports'); Object.defineProperty(I, 'exports', { get(){ return 'pe' }, configurable: true, enumerable: true }); var r = inst.exports; Object.defineProperty(I, 'exports', d); return r + ':' + typeof inst.exports.seven });
t('proto delete', function(){ var d = Object.getOwnPropertyDescriptor(I, 'exports'); delete I.exports; var r = typeof inst.exports; Object.defineProperty(I, 'exports', d); return r + ':' + typeof inst.exports });
t('proto data', function(){ var d = Object.getOwnPropertyDescriptor(I, 'exports'); Object.defineProperty(I, 'exports', { value: 'dv', configurable: true }); var r = inst.exports; Object.defineProperty(I, 'exports', d); return r });
t('proto setter', function(){ var d = Object.getOwnPropertyDescriptor(I, 'exports'); var seen; Object.defineProperty(I, 'exports', { get: d.get, set(v){ seen = v }, configurable: true, enumerable: true }); inst.exports = 'w'; Object.defineProperty(I, 'exports', d); return seen });
t('subclass', function(){ class X extends WebAssembly.Instance { get exports(){ return { wrapped: super.exports } } } var x = new X(new WebAssembly.Module(SEVEN)); return typeof x.exports.wrapped.seven + ':' + (x instanceof X) + ':' + (Object.getPrototypeOf(x) === X.prototype) });
t('subclass plain', function(){ class X extends WebAssembly.Instance {} var x = new X(new WebAssembly.Module(SEVEN)); return x.exports.seven() + ':' + (x.exports === iget.call(x)) });
t('subclass fields', function(){ class X extends WebAssembly.Instance { tag = 'f'; constructor(m){ super(m); this.n = 1 } } var x = new X(new WebAssembly.Module(SEVEN)); return x.tag + x.n + x.exports.seven() });
t('reflect construct', function(){ function F(){}; F.prototype = Object.create(I); F.prototype.hello = function(){ return 'hi' }; var x = Reflect.construct(WebAssembly.Instance, [new WebAssembly.Module(SEVEN)], F); return x.hello() + ':' + x.exports.seven() + ':' + (x instanceof F) + ':' + (Object.getPrototypeOf(x) === F.prototype) });
t('reflect construct null proto', function(){ function F(){}; F.prototype = null; var x = Reflect.construct(WebAssembly.Instance, [new WebAssembly.Module(SEVEN)], F); return (Object.getPrototypeOf(x) === I) + ':' + typeof x.exports });
t('setPrototypeOf null', function(){ var x = mk(); Object.setPrototypeOf(x, null); return typeof x.exports + ':' + typeof iget.call(x).seven });
t('setPrototypeOf obj', function(){ var x = mk(); Object.setPrototypeOf(x, { exports: 'pe' }); return x.exports + ':' + typeof iget.call(x).seven });
t('setPrototypeOf back', function(){ var x = mk(); Object.setPrototypeOf(x, null); Object.setPrototypeOf(x, I); return typeof x.exports.seven });
t('create', function(){ return Object.create(I).exports });
t('create from instance', function(){ return Object.create(inst).exports });
t('reflect get receiver', function(){ return typeof Reflect.get(I, 'exports', inst).seven });
t('reflect get bad receiver', function(){ return Reflect.get(I, 'exports', {}) });
t('reflect get no receiver', function(){ return Reflect.get(I, 'exports') });
t('reflect set', function(){ return Reflect.set(I, 'exports', 1, inst) });
t('reflect set plain receiver', function(){ var r = {}; return Reflect.set(I, 'exports', 1, r) + ':' + Object.keys(r) });
t('reflect set no receiver', function(){ return Reflect.set(I, 'exports', 1) });
t('reflect has', function(){ return Reflect.has(I, 'exports') + ':' + Reflect.has(inst, 'exports') + ':' + ('exports' in inst) });
t('own keys', function(){ return Reflect.ownKeys(I).map(String).join() });
t('descriptors', function(){ var d = Object.getOwnPropertyDescriptor(I, 'exports'); return [typeof d.get, d.set, d.enumerable, d.configurable, d.get.name, d.get.length, Object.getOwnPropertyNames(d.get).join(), typeof d.get.prototype].join() });
t('getter name length desc', function(){ var n = Object.getOwnPropertyDescriptor(iget, 'name'), l = Object.getOwnPropertyDescriptor(iget, 'length'); return [n.value, n.writable, n.enumerable, n.configurable, l.value, l.writable, l.enumerable, l.configurable].join() });
t('new getter', function(){ return new iget() });
t('getter define', function(){ var x = {}; Object.defineProperty(x, 'n', { get: iget }); return x.n });
t('getter define ok', function(){ var x = mk(); Object.defineProperty(x, 'n', { get: iget }); return typeof x.n.seven });
t('getter define setter', function(){ var x = mk(); Object.defineProperty(x, 'n', { set: iget }); x.n = 3; return 'ok' });
t('proto chain', function(){ return (Object.getPrototypeOf(I) === Object.prototype) + ':' + (inst.constructor === WebAssembly.Instance) + ':' + (I.constructor === WebAssembly.Instance) });
t('tag', function(){ return Object.prototype.toString.call(inst) + ':' + Object.prototype.toString.call(I) + ':' + String(inst) + ':' + inst });
t('tag proto override', function(){ var d = Object.getOwnPropertyDescriptor(I, Symbol.toStringTag); Object.defineProperty(I, Symbol.toStringTag, { value: 'Z', configurable: true }); var r = Object.prototype.toString.call(inst); Object.defineProperty(I, Symbol.toStringTag, d); return r });
t('exports object', function(){ var e = inst.exports; return [Object.isFrozen(e), Object.getPrototypeOf(e), Object.keys(e).join(), e === inst.exports].join() });
t('exports after gc', function(){ var e = mk().exports; gc(); return e.seven() });
t('exports many', function(){ var s = 0; for (var i = 0; i < 30; i++) { var x = mk(); s += x.exports.seven() + (x.exports === x.exports ? 1 : 0) } return s });
t('for in', function(){ var r = []; for (var k in inst) r.push(k); return r });
t('keys', function(){ return Object.keys(inst).length + ':' + Object.keys(I) });
t('foreign get', function(){ var x = new o.WebAssembly.Instance(new o.WebAssembly.Module(SEVEN)); return (oiget.call(inst) === inst.exports) + ':' + (iget.call(x) === x.exports) + ':' + (Object.getPrototypeOf(x.exports) === null) + ':' + (x.exports.seven() === 7) });
t('foreign identity', function(){ var x = new o.WebAssembly.Instance(new o.WebAssembly.Module(SEVEN)); return (Object.getPrototypeOf(x) === oi) + ':' + (iget === oiget) + ':' + (Object.getOwnPropertyDescriptor(oi, 'exports').get === oiget) });
t('foreign errors', function(){ var r = []; try { oiget.call(1) } catch (e) { r.push(e instanceof o.TypeError, e instanceof TypeError) } try { iget.call(1) } catch (e) { r.push(e instanceof o.TypeError, e instanceof TypeError) } return r });
t('foreign implicit error', function(){ try { Object.create(oi).exports } catch (e) { return (e instanceof o.TypeError) + ':' + (e instanceof TypeError) } });
t('foreign fn realm', function(){ return (Object.getPrototypeOf(oiget) === o.Function.prototype) + ':' + (Object.getPrototypeOf(iget) === Function.prototype) });
t('foreign class', function(){ class X extends o.WebAssembly.Instance { get exports(){ return super.exports } } var x = new X(new o.WebAssembly.Module(SEVEN)); return (x instanceof o.WebAssembly.Instance) + ':' + x.exports.seven() });
t('foreign reflect construct', function(){ var x = Reflect.construct(o.WebAssembly.Instance, [new o.WebAssembly.Module(SEVEN)], WebAssembly.Instance); return (Object.getPrototypeOf(x) === I) + ':' + x.exports.seven() });
t('foreign borrowed', function(){ var x = new o.WebAssembly.Instance(new o.WebAssembly.Module(SEVEN)); var d = { exports: undefined, __proto__: null }; Object.defineProperty(d, 'e', { get: iget }); try { return d.e } catch (e) { return e.name } });
t('instance of other module', function(){ var x = new WebAssembly.Instance(new WebAssembly.Module(SEVEN)); var y = new WebAssembly.Instance(new WebAssembly.Module(SEVEN)); return (x.exports === y.exports) + ':' + (x.exports.seven === y.exports.seven) });
