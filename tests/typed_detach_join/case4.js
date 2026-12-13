function t(l,f){try{print(l,'=>',JSON.stringify(f()));}catch(e){print(l,'!!',e.name+': '+e.message);}}
function det(C, n, off, len){ var b = new ArrayBuffer(16); var a = new C(b, off||0, len); b.transfer(); return a }
function oob(){ var b = new ArrayBuffer(8, { maxByteLength: 16 }); var a = new Uint8Array(b, 4, 4); b.resize(6); return a }
function oob2(){ var b = new ArrayBuffer(8, { maxByteLength: 16 }); var a = new Uint8Array(b, 4); b.resize(2); return a }
var log = [];
// The print calls that these programs make through hooks of typed arrays: own and
// inherited, direct and through aliases and promise reactions.
t('print subclass join', ()=>{ class A extends Uint8Array { join(){ return 'JJ' } } print(new A(2)); return 1 });
t('print subclass toString', ()=>{ class A extends Uint8Array { toString(){ return 'TT' } } print(new A(2)); return 1 });
t('print subclass detached', ()=>{ class A extends Uint8Array {} var b = new ArrayBuffer(4); var a = new A(b); b.transfer(); print(a); return 1 });
t('print subclass join detached', ()=>{ class A extends Uint8Array { join(){ return 'JJ' } } var b = new ArrayBuffer(4); var a = new A(b); b.transfer(); print(a); return 1 });
t('print own toString detached', ()=>{ var b = new ArrayBuffer(4); var a = new Uint8Array(b); a.toString = function(){ return 'OWN' }; b.transfer(); print(a); return 1 });
t('print hook detaches', ()=>{ var b = new ArrayBuffer(4); var a = new Uint8Array(b); a.join = function(){ b.transfer(); return 'x' }; print(a); print(String(a)); return 1 });
t('computed obj key', ()=>({ [det(Uint8Array)]: 1 }));
t('print own toString',()=>{var a=new Uint8Array(2);a.toString=function(){return 'own'};print(a);return 1});
var log = [];
function show(l, f) { log.length = 0; try { var r = f(); print(l, '=>', JSON.stringify(r), log.join('|')); } catch (e) { print(l, '!!', e.name + ': ' + e.message, log.join('|')); } }
function mk(C, hooks) { var a = new (C || Uint8Array)(3); a[0] = 7; Object.assign(a, hooks); return a; }
class Sub extends Uint8Array { join(s) { log.push('subjoin'); return 'SJ'; } }
class SubTS extends Uint8Array { toString() { log.push('subts'); return 'STS'; } }
class SubDet extends Uint8Array {}
var p = print, q = p.bind(null), box = { m: print };

show('own join', () => print(mk(0, { join() { log.push('j'); return 'JJ'; } })));
show('own toString', () => print(mk(0, { toString() { log.push('t'); return 'TT'; } })));
show('own valueOf only', () => print(mk(0, { valueOf() { log.push('v'); return 5; } })));
show('own toPrimitive', () => print(mk(0, { [Symbol.toPrimitive](h) { log.push('tp:' + h); return 'PRIM'; } })));
show('toPrimitive returns object', () => print(mk(0, { [Symbol.toPrimitive]() { return {}; } })));
show('toPrimitive returns symbol', () => print(mk(0, { [Symbol.toPrimitive]() { return Symbol('s'); } })));
show('toString returns symbol', () => print(mk(0, { toString() { return Symbol('s'); } })));
show('toString returns object, valueOf', () => print(mk(0, { toString() { log.push('t'); return {}; }, valueOf() { log.push('v'); return 'VV'; } })));
show('both return objects', () => print(mk(0, { toString() { return {}; }, valueOf() { return {}; } })));
show('toString throws', () => print(mk(0, { toString() { throw new RangeError('boom'); } })));
show('join non callable falls to Object toString', () => print(mk(0, { join: 5 })));
show('toPrimitive non callable', () => print(mk(0, { [Symbol.toPrimitive]: 5 })));
show('toPrimitive null', () => print(mk(0, { [Symbol.toPrimitive]: null })));
show('subclass join', () => print(new Sub(2)));
show('subclass toString', () => print(new SubTS(2)));
show('subclass plain', () => print(new SubDet(2)));
show('alias own join', () => p(mk(0, { join() { log.push('j'); return 'JJ'; } })));
show('alias subclass', () => p(new Sub(2)));
show('bound alias', () => q(new Sub(2)));
show('method alias', () => box.m(new Sub(2)));
show('call', () => print.call(null, new Sub(2)));
show('apply', () => print.apply(null, [new Sub(2), 'z']));
show('Reflect.apply', () => Reflect.apply(print, null, [new Sub(2), 'z']));
show('forEach', () => [new Sub(2), new SubTS(1)].forEach(print));
show('map', () => [new SubTS(1)].map(print).length);
show('order', () => print(mk(0, { join() { log.push('a'); return 'A'; } }), 'mid', mk(0, { toString() { log.push('b'); return 'B'; } }), mk(0, { join() { log.push('c'); return 'C'; } })));
show('error stops later', () => print(mk(0, { join() { log.push('a'); throw new Error('x'); } }), mk(0, { join() { log.push('b'); return 'B'; } })));
show('symbol before hook', () => print(Symbol('s'), mk(0, { join() { log.push('a'); return 'A'; } })));
show('plain symbol', () => print(Symbol('s')));
show('plain symbol alias', () => p(Symbol('s')));
show('many args', () => print(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, new Sub(1), 12));
show('thirty two args', () => p.apply(null, [].concat(Array(31).fill('x'), [new Sub(1)])));
show('detach in join', () => { var b = new ArrayBuffer(4), a = new Uint8Array(b); a.join = function () { log.push('d'); b.transfer(); return 'x'; }; print(a); print(String(a)); });
show('detached subclass', () => { var b = new ArrayBuffer(4), a = new SubDet(b); b.transfer(); print(a); });
show('detached subclass alias', () => { var b = new ArrayBuffer(4), a = new SubDet(b); b.transfer(); p(a); });
show('detached subclass in promise', () => { var b = new ArrayBuffer(4), a = new SubDet(b); b.transfer(); Promise.resolve(a).then(print).catch(e => log.push('caught ' + e.name)); return 1; });
show('detached plain alias', () => { var b = new ArrayBuffer(4), a = new Uint8Array(b); b.transfer(); p(a); });
show('detached own toString alias', () => { var b = new ArrayBuffer(4), a = new Uint8Array(b); a.toString = function () { return 'OWN'; }; b.transfer(); p(a); });
show('oob length tracking', () => { var b = new ArrayBuffer(8, { maxByteLength: 16 }); var a = new SubDet(b, 4, 4); b.resize(6); print(a); });
show('proto toString replaced', () => { var T = Object.getPrototypeOf(Uint8Array.prototype), old = T.toString; T.toString = function () { log.push('proto'); return 'PT'; }; try { print(new Uint8Array(2)); p(new Uint8Array(2)); } finally { T.toString = old; } });
show('proto join replaced', () => { var old = Uint8Array.prototype.join; Uint8Array.prototype.join = function () { log.push('pj'); return 'PJ'; }; try { print(new Uint8Array(2)); } finally { if (old) Uint8Array.prototype.join = old; else delete Uint8Array.prototype.join; } });
show('typed proto toPrimitive', () => { Object.defineProperty(Uint8Array.prototype, Symbol.toPrimitive, { value() { log.push('ptp'); return 'PTP'; }, configurable: true }); try { print(new Uint8Array(2)); } finally { delete Uint8Array.prototype[Symbol.toPrimitive]; } });
show('bigint typed own join', () => print(Object.assign(new BigInt64Array(2), { join() { log.push('bj'); return 'BJ'; } })));
show('float subclass', () => { class F extends Float64Array { toString() { return 'F!'; } } print(new F(2)); });
show('promise then print', () => { Promise.resolve(new Sub(1)).then(print); return 'queued'; });
show('promise reaction throws', () => { Promise.resolve(new Sub(1)).then(v => p(Object.assign(new Uint8Array(1), { join() { throw new TypeError('inreaction'); } }))).catch(e => print('caught', e.message)); return 'q'; });
show('hook runs once', () => { var n = 0; var a = mk(0, { join() { n++; return 'J'; } }); print(a); p(a); return n; });
show('hook receives this and args', () => { var a = mk(0, { join(...args) { log.push(this === a, args.length, new.target === undefined); return 'JJ'; } }); print(a); p(a); });
show('hook return coerced', () => print(mk(0, { join() { return 12; } }), mk(0, { toString() { return true; } }), mk(0, { toString() { return null; } })));
show('hook return long', () => print(mk(0, { join() { return 'ab'.repeat(3); } })));
show('print returns undefined', () => [print(new Sub(1)), p(new Sub(1))].map(String).join());
show('typeof result', () => typeof print(new Sub(1)));
show('print this', () => { 'use strict'; return print.call(undefined, new Sub(1)); });
