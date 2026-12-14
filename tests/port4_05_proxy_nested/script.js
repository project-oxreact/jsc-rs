var log = [];
function note(n) { log.push(n); }
function P(target, tag, over) {
    var h = {};
    ['getPrototypeOf','setPrototypeOf','isExtensible','preventExtensions','getOwnPropertyDescriptor','defineProperty','has','get','set','deleteProperty','ownKeys','apply','construct'].forEach(function (k) {
        h[k] = function () { note(tag + ':' + k); return Reflect[k].apply(Reflect, arguments); };
    });
    for (var k in over) h[k] = over[k];
    return new Proxy(target, h);
}
function Q(target, tag) { // the handler is itself a proxy
    return new Proxy(target, new Proxy({}, { get: function (_, k) { note(tag + '?' + String(k)); return undefined; } }));
}
function show(v) { if (v === null) return 'null'; if (typeof v === 'object') return JSON.stringify(v) || 'object'; return String(v); }
function run(label, f) {
    log = [];
    var out;
    try { out = show(f()); } catch (e) { out = 'THROW ' + e.constructor.name + ': ' + e.message; }
    print(label, '=>', out, '|', log.join(), '|');
}
function two() { return P(P({a: 1, b: 2}, 'in'), 'out'); }
var ops = [
    ['get', p => p.a], ['get missing', p => p.zz], ['set', p => { p.a = 5; return p.a; }],
    ['strict set', p => (function () { 'use strict'; p.b = 9; return p.b; })()],
    ['has', p => 'a' in p], ['has missing', p => 'zz' in p], ['delete', p => delete p.a],
    ['hasOwn', p => Object.prototype.hasOwnProperty.call(p, 'a')],
    ['gopd', p => Object.getOwnPropertyDescriptor(p, 'a')], ['gopd missing', p => Object.getOwnPropertyDescriptor(p, 'zz')],
    ['penum', p => Object.prototype.propertyIsEnumerable.call(p, 'a')],
    ['define', p => Object.defineProperty(p, 'c', {value: 3, enumerable: true}).c],
    ['reflect define', p => Reflect.defineProperty(p, 'c', {value: 3})],
    ['keys', p => Object.keys(p)], ['names', p => Object.getOwnPropertyNames(p)], ['ownKeys', p => Reflect.ownKeys(p)],
    ['entries', p => Object.entries(p)], ['values', p => Object.values(p)],
    ['gopds', p => Object.getOwnPropertyDescriptors(p)],
    ['getProto', p => Object.getPrototypeOf(p) === Object.prototype], ['setProto', p => Reflect.setPrototypeOf(p, null)],
    ['Object.setProto', p => { Object.setPrototypeOf(p, null); return 1; }],
    ['isExtensible', p => Object.isExtensible(p)], ['preventExtensions', p => Reflect.preventExtensions(p)],
    ['freeze', p => { Object.freeze(p); return Object.isFrozen(p); }], ['seal', p => { Object.seal(p); return Object.isSealed(p); }],
    ['isFrozen', p => Object.isFrozen(p)], ['forin', p => { var r = []; for (var k in p) r.push(k); return r; }],
    ['json', p => JSON.stringify(p)], ['assign', p => Object.assign({}, p)], ['spread', p => ({...p})],
    ['toString', p => Object.prototype.toString.call(p)], ['isArray', p => Array.isArray(p)],
    ['create data', p => { class B { constructor() { return p; } } class C extends B { x = 1; } new C(); return p.x; }],
];
for (const [name, f] of ops) run(name, () => f(two()));
for (const [name, f] of ops) run('handler ' + name, () => f(Q({a: 1, b: 2}, 'h')));
for (const [name, f] of ops) run('handler over proxy ' + name, () => f(Q(Q({a: 1, b: 2}, 'i'), 'o')));
for (const [name, f] of ops) run('empty over trapped ' + name, () => f(new Proxy(P({a: 1, b: 2}, 'in'), {})));

// Invariants answered by a proxy target.
function locked() { var o = {}; Object.defineProperty(o, 'k', {value: 1}); return o; }
run('bad get', () => P(P(locked(), 'in'), 'out', {get: () => 2}).k);
run('bad set', () => { P(P(locked(), 'in'), 'out', {set: () => true}).k = 2; });
run('bad has', () => 'k' in P(P(locked(), 'in'), 'out', {has: () => false}));
run('bad delete', () => delete P(P(locked(), 'in'), 'out', {deleteProperty: () => true}).k);
run('bad gopd', () => Object.getOwnPropertyDescriptor(P(P(locked(), 'in'), 'out', {getOwnPropertyDescriptor: () => undefined}), 'k'));
run('bad define', () => Reflect.defineProperty(P(P({}, 'in'), 'out', {defineProperty: () => true}), 'z', {configurable: false}));
run('bad ownKeys', () => Reflect.ownKeys(P(P(locked(), 'in'), 'out', {ownKeys: () => []})));
run('bad ownKeys extra', () => Reflect.ownKeys(P(P(Object.preventExtensions({a: 1}), 'in'), 'out', {ownKeys: () => ['a', 'b']})));
run('bad ownKeys lost', () => Reflect.ownKeys(P(P(Object.preventExtensions({a: 1}), 'in'), 'out', {ownKeys: () => []})));
run('bad getProto', () => Object.getPrototypeOf(P(P(Object.preventExtensions({}), 'in'), 'out', {getPrototypeOf: () => null})));
run('bad setProto', () => Reflect.setPrototypeOf(P(P(Object.preventExtensions({}), 'in'), 'out', {setPrototypeOf: () => true}), null));
run('bad isExtensible', () => Object.isExtensible(P(P({}, 'in'), 'out', {isExtensible: () => false})));
run('bad preventExtensions', () => Reflect.preventExtensions(P(P({}, 'in'), 'out', {preventExtensions: () => true})));
run('inner throws', () => Reflect.ownKeys(P(P({a: 1}, 'in', {isExtensible: () => { throw new RangeError('inner'); }}), 'out')));
run('revoked handler', () => { var r = Proxy.revocable({}, {}); var p = new Proxy({}, r.proxy); r.revoke(); return p.a; });
run('revoked target', () => { var r = Proxy.revocable({}, {}); var p = P(r.proxy, 'out', {has: () => false}); r.revoke(); return 'a' in p; });
run('non-callable via handler proxy', () => new Proxy({}, new Proxy({}, {get: () => 3})).a);
run('handler get throws', () => new Proxy({}, new Proxy({}, {get: () => { throw new SyntaxError('h'); }})).a);
run('handler target getter', () => new Proxy({a: 1}, new Proxy({ get has() { note('getter'); return () => true; } }, {})) && ('q' in new Proxy({a: 1}, new Proxy({ get has() { note('getter'); return () => true; } }, {}))));
run('three deep handlers', () => { var h = {has: () => true}; for (var i = 0; i < 3; i++) h = new Proxy(h, {get: (t, k) => { note('d' + k); return t[k]; }}); return 'q' in new Proxy({}, h); });

// The trap function is a callable proxy, so its own apply trap runs first.
function fnp(f) { return new Proxy(f, {apply: (t, th, a) => { note('apply'); return Reflect.apply(t, th, a); }}); }
run('callable proxy trap', () => new Proxy({}, {has: fnp(() => true)}) && ('x' in new Proxy({}, {has: fnp(() => true)})));
run('callable proxy trap invariant', () => 'k' in new Proxy(locked(), {has: fnp(() => false)}));
run('callable proxy gopd invariant', () => Object.getOwnPropertyDescriptor(new Proxy(locked(), {getOwnPropertyDescriptor: fnp(() => undefined)}), 'k'));
run('bound trap invariant', () => 'k' in new Proxy(locked(), {has: (() => false).bind()}));
