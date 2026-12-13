// SPDX-License-Identifier: BSD-3-Clause
//! `Object.assign` and own-property descriptor regressions for typed-array
//! sources and virtual indices.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function t(name, fn) {
    try { print(name + ':ok:' + String(fn())); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
function keys(o) {
    let ks = Reflect.ownKeys(o);
    let out = [];
    for (let i = 0; i < ks.length; i++) {
        let k = ks[i];
        out.push(typeof k === 'symbol' ? 'sym:' + k.description : String(k));
    }
    return out.join(',');
}
function desc(o, k) {
    let x = Object.getOwnPropertyDescriptor(o, k);
    return x ? [typeof x.value === 'undefined' ? 'undef' : x.value,
        x.writable, x.enumerable, x.configurable].join(',') : 'none';
}

t('assign-typed', function () {
    return JSON.stringify(Object.assign({}, new Uint8Array([7, 8])));
});
t('assign-typed-offset', function () {
    let v = new Uint8Array(new ArrayBuffer(4), 1, 2);
    v[0] = 5; v[1] = 6;
    return JSON.stringify(Object.assign({}, v));
});
t('assign-typed-extra', function () {
    let v = new Uint8Array([7, 8]);
    v.x = 3;
    let k = Symbol('k');
    v[k] = 4;
    let o = Object.assign({}, v);
    return [o[0], o[1], o.x, o[k]].join(',');
});
t('assign-typed-oob', function () {
    let ab = new ArrayBuffer(8, {maxByteLength: 8});
    let v = new Uint8Array(ab, 0, 4);
    v[0] = 1;
    ab.resize(0);
    return JSON.stringify(Object.assign({}, v));
});
t('assign-string', function () {
    return JSON.stringify(Object.assign({}, 'ab'));
});
t('assign-symbol', function () {
    let k = Symbol('k');
    let src = {a: 1};
    src[k] = 2;
    let o = Object.assign({}, src);
    return [o.a, Object.getOwnPropertySymbols(o).length, o[k]].join(',');
});
t('assign-nonenum', function () {
    let src = {a: 1};
    Object.defineProperty(src, 'b', {value: 2, enumerable: false});
    return Object.keys(Object.assign({}, src)).join(',');
});
t('assign-order', function () {
    return Object.keys(Object.assign({}, {b: 1, 2: 2, a: 3, 1: 4})).join(',');
});
t('assign-later', function () {
    let o = Object.assign({}, {a: 1, b: 2}, {a: 3, c: 4});
    return Object.keys(o).join(',') + ':' + o.a;
});
t('assign-null-sources', function () {
    return JSON.stringify(Object.assign({}, null, undefined, 5, true, 1n, Symbol('x')));
});
t('assign-array', function () {
    return JSON.stringify(Object.assign({}, [7, 8]));
});
t('assign-typed-frozen', function () {
    return Object.assign(Object.freeze({}), new Uint8Array([7]));
});
t('assign-typed-noext', function () {
    return Object.assign(Object.preventExtensions({}), new Uint8Array([7]));
});
t('assign-index-noext', function () {
    return Object.assign(Object.preventExtensions({}), {0: 7});
});

t('gopd-typed-keys', function () {
    return keys(Object.getOwnPropertyDescriptors(new Uint8Array([7, 8])));
});
t('gopd-typed-desc', function () {
    let x = Object.getOwnPropertyDescriptors(new Uint8Array([7, 8]));
    return [x[0].value, x[0].writable, x[0].enumerable, x[0].configurable].join(',');
});
t('gopd-typed-extra', function () {
    let v = new Uint8Array([7, 8]);
    v.x = 3;
    let k = Symbol('k');
    v[k] = 4;
    let x = Object.getOwnPropertyDescriptors(v);
    return keys(x) + ':' + x.x.value + ':' + x[k].value;
});
t('gopd-typed-oob', function () {
    let ab = new ArrayBuffer(8, {maxByteLength: 8});
    let v = new Uint8Array(ab, 0, 4);
    v[0] = 1;
    ab.resize(0);
    return keys(Object.getOwnPropertyDescriptors(v));
});
t('gopd-dataview', function () {
    return keys(Object.getOwnPropertyDescriptors(new DataView(new ArrayBuffer(8))));
});
t('gopd-arraybuffer', function () {
    return keys(Object.getOwnPropertyDescriptors(new ArrayBuffer(8)));
});
t('gopd-order', function () {
    let src = {b: 1, 2: 2, a: 3, 1: 4};
    Object.defineProperty(src, 'hidden', {value: 5});
    let x = Object.getOwnPropertyDescriptors(src);
    return keys(x) + ':' + x[1].value + ':' + x.a.value + ':' + x.hidden.enumerable;
});
t('gopd-symbol', function () {
    let k = Symbol('k');
    let x = Object.getOwnPropertyDescriptors({a: 1, [k]: 2});
    return keys(x) + ':' + x[k].value;
});
t('gopd-null', function () {
    return Object.getOwnPropertyDescriptors(null);
});
t('gopd-undefined', function () {
    return Object.getOwnPropertyDescriptors(undefined);
});
t('get-typed-index', function () {
    return desc(new Uint8Array([7, 8]), 0);
});
t('get-typed-missing', function () {
    return desc(new Uint8Array([7, 8]), 2);
});
t('assign-getter', function () {
    let log = [];
    let src = {get a(){ log.push('get a'); return this.v}, v: 1, b: 2};
    let o = Object.assign({}, src);
    return [o.a, o.b, log.join('+')].join(',');
});
t('assign-getter-symbol', function () {
    let k = Symbol('k'), log = [];
    let src = {};
    Object.defineProperty(src, k, {get: function(){ log.push('get'); return 7 }, enumerable: true, configurable: true});
    let o = Object.assign({}, src);
    return [o[k], Object.getOwnPropertySymbols(o).length, log.join('+')].join(',');
});
t('assign-getter-mutation', function () {
    let log = [];
    let src = {get a(){ log.push('a'); delete src.b; Object.defineProperty(src, 'c', {enumerable: false}); Object.defineProperty(src, 'd', {enumerable: true}); src.e = 5; return 1 }, b: 2, c: 3, d: 4};
    Object.defineProperty(src, 'd', {enumerable: false});
    let o = Object.assign({}, src);
    return [keys(o), o.a, o.b, o.c, o.d, log.join('+')].join('|');
});
t('assign-setter-inherited', function () {
    let log = [];
    let proto = {set x(v){ log.push('x' + v); this.y = v }};
    let target = Object.create(proto);
    Object.assign(target, {a: 1, x: 2, b: 3});
    return [keys(target), target.a, target.y, target.x, log.join('+')].join(',');
});
t('assign-setter-own', function () {
    let log = [];
    let target = {};
    Object.defineProperty(target, 'x', {set: function(v){ log.push('s' + v); this.y = v }, configurable: true});
    Object.assign(target, {x: 4, z: 5});
    return [log.join('+'), target.y, target.z, keys(target)].join(',');
});
t('assign-getter-throw', function () {
    let sink = {};
    try { Object.assign(sink, {a: 1, get b(){ throw new RangeError('x') }, c: 3}); return 'no'; }
    catch (e) { return [e.name, keys(sink)].join(':'); }
});
t('assign-setter-throw', function () {
    let log = [];
    let target = {set b(v){ log.push('b' + v); throw new Error('set') }};
    target.a = 0;
    try { Object.assign(target, {a: 1, b: 2, c: 3}); return 'no'; }
    catch (e) { return [e.name, e.message, log.join('+'), keys(target)].join(':'); }
});
t('assign-gc', function () {
    function makeSource() { let token = {v: 9}; let src = {}; Object.defineProperty(src, 'a', {get: function(){ return token.v }, enumerable: true}); return src; }
    let src = makeSource();
    gc();
    let out = Object.assign({}, src);
    gc();
    function makePair() { let value = {n: 1}; let s = {get a(){ return value }}; return [Object.assign({}, s), value]; }
    let pair = makePair();
    gc();
    return [out.a, pair[0].a === pair[1]].join(',');
});
t('assign-setter-gc', function () {
    let kept;
    let target = {set a(v){ gc(); kept = v.n }};
    Object.assign(target, {get a(){ return {n: 8} }});
    return kept;
});
t('assign-multi-source', function () {
    let log = [];
    let k = Symbol('k');
    let first = {get a(){ log.push('a'); return 1 }};
    let second = {};
    Object.defineProperty(second, 'b', {get: function(){ log.push('b'); return 2 }, enumerable: true});
    second[k] = 3;
    let out = Object.assign({}, first, second);
    return [out.a, out.b, out[k], log.join('+')].join(',');
});
t('assign-ordered-visibility', function () {
    let target = {};
    let src = {get a(){ return 1 }, get b(){ return target.a + 1 }};
    Object.assign(target, src);
    return [target.a, target.b].join(',');
});
t('assign-setter-order', function () {
    let log = [];
    let src = {get a(){ log.push('get a'); return 1 }, get b(){ log.push('get b'); return 2 }};
    let target = {set a(v){ log.push('set a=' + v) }, set b(v){ log.push('set b=' + v) }};
    Object.assign(target, src);
    return log.join('+');
});
t('assign-symbol-setter', function () {
    let k = Symbol('k'), log = [];
    let src = {};
    Object.defineProperty(src, k, {get: function(){ log.push('get'); return 6 }, enumerable: true});
    let target = {};
    Object.defineProperty(target, k, {set: function(v){ log.push('set' + v); this.v = v }, configurable: true});
    Object.assign(target, src);
    return [target.v, log.join('+'), Object.getOwnPropertySymbols(target).length].join(',');
});
t('assign-proto-setter', function () {
    let src = {};
    Object.defineProperty(src, '__proto__', {value: {tag: 5}, enumerable: true, configurable: true, writable: true});
    let target = {};
    Object.assign(target, src);
    return [Object.getPrototypeOf(target).tag, Object.hasOwn(target, '__proto__')].join(',');
});
t('assign-number-target', function () {
    let r = Object.assign(1, {a: 2});
    return [typeof r, r instanceof Number, Object.getPrototypeOf(r) === Number.prototype, r.valueOf(), r.a, keys(r), desc(r, 'a')].join('|');
});
t('assign-boolean-target', function () {
    let tr = Object.assign(true, {x: 1});
    let fa = Object.assign(false);
    return [typeof tr, tr instanceof Boolean, Object.getPrototypeOf(tr) === Boolean.prototype, tr.valueOf(), tr.x, fa.valueOf(), fa instanceof Boolean, keys(fa)].join('|');
});
t('assign-number-symbol', function () {
    let s = Symbol('s'), log = [], src = {get a(){ log.push('a'); return 1 }};
    src[s] = 2;
    let r = Object.assign(3, src);
    let syms = Object.getOwnPropertySymbols(r);
    return [r.valueOf(), r.a, r[s], log.join(','), syms.length, syms[0] === s, Object.getOwnPropertyDescriptor(r, s).enumerable, keys(r)].join('|');
});
t('assign-number-symbol-getter', function () {
    let s = Symbol('s'), log = [], src = {};
    Object.defineProperty(src, s, {get: function(){ log.push('s'); return 9 }, enumerable: true});
    let r = Object.assign(6, src);
    return [r[s], log.join(','), Object.getOwnPropertyDescriptor(r, s).enumerable].join('|');
});
t('assign-number-negative-zero', function () {
    let r = Object.assign(-0, {});
    return [Object.is(r.valueOf(), -0), r instanceof Number, String(Object.assign(NaN, {}).valueOf())].join('|');
});
t('assign-number-string-source', function () {
    let r = Object.assign(1, 'ab');
    return [r[0], r[1], Object.keys(r).join(','), r.length].join('|');
});
t('assign-number-descriptors', function () {
    let r = Object.assign(1, {a: 2});
    let d = Object.getOwnPropertyDescriptor(r, 'a');
    return [Object.isExtensible(r), Object.isFrozen(r), d.writable, d.enumerable, d.configurable, Object.getOwnPropertyNames(r).join(','), Object.getOwnPropertySymbols(r).length].join('|');
});
t('assign-number-existing-prototype', function () {
    let r = Object.assign(1, {toString: 'own'});
    return [r.toString, typeof Number.prototype.toString, Object.getOwnPropertyDescriptor(r, 'toString').value, r.valueOf()].join('|');
});
t('assign-number-mutation', function () {
    let log = [];
    let src = {get a(){ log.push('a'); delete src.b; return 1 }, b: 2, c: 3};
    let r = Object.assign(4, src);
    return [r.a, r.b, r.c, Object.keys(r).join(','), log.join(',')].join('|');
});
t('assign-number-typed-source', function () {
    let r = Object.assign(5, new Uint8Array([7, 8]));
    return [r[0], r[1], r.valueOf(), keys(r)].join('|');
});
t('assign-number-identity', function () {
    let r = Object.assign(7, {});
    return [r !== 7, r == 7, r === r, Object.assign(7, {}) === r].join('|');
});
t('assign-symbol-target', function () {
    let s = Symbol('s');
    let r = Object.assign(s, {x: 1});
    return [typeof r, r instanceof Symbol, Object.getPrototypeOf(r) === Symbol.prototype,
        r.valueOf() === s, r.x, keys(r), desc(r, 'x')].join('|');
});
t('assign-symbol-target-symbol-key', function () {
    let s = Symbol('s'), k = Symbol('k'), src = {};
    src[k] = 2;
    let r = Object.assign(s, src);
    let syms = Object.getOwnPropertySymbols(r);
    return [r[k], syms.length, syms[0] === k, desc(r, k), keys(r)].join('|');
});
t('assign-symbol-target-empty', function () {
    let s = Symbol('s');
    let r = Object.assign(s);
    return [r.valueOf() === s, Object.keys(r).join(','), Object.getOwnPropertySymbols(r).length,
        Reflect.ownKeys(r).length].join('|');
});
t('assign-symbol-target-identity', function () {
    let s = Symbol('s');
    let r = Object.assign(s, {});
    return [r !== s, r == s, r === r, Object.assign(s, {}) === r].join('|');
});
t('assign-symbol-target-getter', function () {
    let s = Symbol('s'), log = [], src = {get a(){ log.push('a'); return 1 }};
    let r = Object.assign(s, src);
    return [r.a, log.join('+')].join('|');
});
t('assign-symbol-target-multi-source', function () {
    let s = Symbol('s');
    let r = Object.assign(s, null, undefined, 5, true, 'ab');
    return [r.valueOf() === s, r[0], r[1], keys(r)].join('|');
});
t('assign-symbol-target-getter-throw', function () {
    let s = Symbol('s');
    try { Object.assign(s, {get b(){ throw new RangeError('x') }}); return 'no'; }
    catch (e) { return [e.name, e.message].join(':'); }
});
t('assign-symbol-target-readonly', function () {
    let s = Symbol('s');
    Object.defineProperty(Symbol.prototype, 'ro', {value: 1, writable: false, configurable: true});
    try { Object.assign(s, {ro: 2}); return 'no'; }
    catch (e) { return [e.name, e.message].join('|'); }
    finally { delete Symbol.prototype.ro; }
});
t('assign-symbol-target-hidden', function () {
    let s = Symbol('s');
    let r = Object.assign(s, {a: 1});
    return [Reflect.ownKeys(r).length, Object.getOwnPropertySymbols(r).length, JSON.stringify(r)].join('|');
});
t('assign-bigint-target', function () {
    let b = 10n;
    let r = Object.assign(b, {x: 1});
    return [typeof r, r instanceof BigInt, Object.getPrototypeOf(r) === BigInt.prototype,
        r.valueOf() === b, r.x, keys(r), desc(r, 'x')].join('|');
});
t('assign-bigint-empty', function () {
    let b = -5n;
    let r = Object.assign(b);
    return [r.valueOf() === b, Object.keys(r).join(','), Object.getOwnPropertySymbols(r).length,
        Reflect.ownKeys(r).length].join('|');
});
t('assign-bigint-symbol', function () {
    let b = 8n, k = Symbol('k'), src = {a: 1};
    src[k] = 2;
    let r = Object.assign(b, src);
    let syms = Object.getOwnPropertySymbols(r);
    return [r.a, r[k], syms.length, syms[0] === k, desc(r, k), keys(r)].join('|');
});
t('assign-bigint-identity', function () {
    let b = 7n;
    let r = Object.assign(b, {});
    return [r !== b, r == b, r === r, Object.assign(b, {}) === r].join('|');
});
t('assign-bigint-inherited-setter', function () {
    let log = [];
    Object.defineProperty(BigInt.prototype, 'up', {set: function (v) { log.push('up' + v); this.y = v; }, configurable: true});
    try {
        let r = Object.assign(4n, {up: 5});
        return [r.y, r.up, log.join('+'), keys(r)].join('|');
    } finally { delete BigInt.prototype.up; }
});
t('assign-bigint-inherited-symbol-setter', function () {
    let k = Symbol('k'), log = [];
    Object.defineProperty(BigInt.prototype, k, {set: function (v) { log.push('k' + v); this.y = v; }, configurable: true});
    try {
        let r = Object.assign(6n, {get a(){ log.push('a'); return 1 }, b: 2});
        let src = {}; src[k] = 3;
        Object.assign(r, src);
        return [r.a, r.b, r.y, log.join('+'), keys(r)].join('|');
    } finally { delete BigInt.prototype[k]; }
});
t('assign-bigint-throwing-setter', function () {
    let log = [];
    Object.defineProperty(BigInt.prototype, 'bad', {set: function (v) { log.push('bad' + v); throw new RangeError('set'); }, configurable: true});
    try {
        Object.assign(9n, {a: 1, bad: 2, c: 3});
        return 'no';
    } catch (e) {
        return [e.name, e.message, log.join('+')].join('|');
    } finally { delete BigInt.prototype.bad; }
});
t('assign-bigint-throwing-symbol-setter', function () {
    let k = Symbol('k'), log = [];
    Object.defineProperty(BigInt.prototype, k, {set: function (v) { log.push('k'); throw new Error('sym'); }, configurable: true});
    try {
        let r = Object.assign(3n, {a: 1});
        let src = {}; src[k] = 2;
        Object.assign(r, src);
        return 'no';
    } catch (e) {
        return [e.name, e.message, log.join('+')].join('|');
    } finally { delete BigInt.prototype[k]; }
});
t('assign-bigint-source-getter-throw', function () {
    Object.assign(2n, {a: 1, get b(){ throw new TypeError('get') }, c: 3});
    return 'no';
});
t('assign-bigint-shadow-valueOf', function () {
    let r = Object.assign(11n, {valueOf: 'own', toString: 'text'});
    return [r.valueOf, r.toString, typeof BigInt.prototype.valueOf].join('|');
});
t('assign-bigint-hidden', function () {
    let r = Object.assign(12n, {a: 1});
    return [Reflect.ownKeys(r).length, Object.getOwnPropertySymbols(r).length, String(r)].join('|');
});
t('assign-bigint-inherited-data', function () {
    BigInt.prototype.inherited = 1;
    try {
        let r = Object.assign(2n, {inherited: 3});
        return [r.inherited, Object.getOwnPropertyDescriptor(r, 'inherited').value, BigInt.prototype.inherited].join('|');
    } finally { delete BigInt.prototype.inherited; }
});
t('assign-bigint-inherited-readonly', function () {
    Object.defineProperty(BigInt.prototype, 'ro', {value: 1, writable: false, configurable: true});
    try { Object.assign(2n, {ro: 3}); return 'no'; }
    catch (e) { return [e.name, e.message].join('|'); }
    finally { delete BigInt.prototype.ro; }
});
t('assign-bigint-inherited-getter-only', function () {
    Object.defineProperty(BigInt.prototype, 'getter', {get: function () { return 1; }, configurable: true});
    try { Object.assign(2n, {getter: 3}); return 'no'; }
    catch (e) { return [e.name, e.message].join('|'); }
    finally { delete BigInt.prototype.getter; }
});
t('assign-bigint-inherited-symbol-data', function () {
    let k = Symbol('k');
    BigInt.prototype[k] = 1;
    try {
        let s = {}; s[k] = 3;
        let r = Object.assign(2n, s);
        return [r[k], Object.getOwnPropertyDescriptor(r, k).value, BigInt.prototype[k]].join('|');
    } finally { delete BigInt.prototype[k]; }
});
t('assign-bigint-inherited-symbol-readonly', function () {
    let k = Symbol('k');
    Object.defineProperty(BigInt.prototype, k, {value: 1, writable: false, configurable: true});
    try {
        let s = {}; s[k] = 3;
        Object.assign(2n, s);
        return 'no';
    } catch (e) { return [e.name, e.message].join('|'); }
    finally { delete BigInt.prototype[k]; }
});
t('assign-bigint-typed-source', function () {
    let r = Object.assign(13n, new Uint8Array([7, 8]));
    return [r.valueOf() === 13n, r[0], r[1], keys(r)].join('|');
});
t('assign-string-target', function () {
    let r = Object.assign('ab', {x: 1});
    return [typeof r, r instanceof String, Object.getPrototypeOf(r) === String.prototype, r.valueOf(), r.x,
        Object.getOwnPropertyNames(r).join(','), Object.keys(r).join(','), desc(r, '0'), desc(r, 'length')].join('|');
});
t('assign-string-empty', function () {
    let r = Object.assign('', {});
    return [r.valueOf(), r.length, Object.getOwnPropertyNames(r).join(','), r instanceof String].join('|');
});
t('assign-string-index-readonly', function () {
    try { Object.assign('ab', {0: 'x'}); return 'no'; }
    catch (e) { return [e.name, e.message].join('|'); }
});
t('assign-string-length-readonly', function () {
    try { Object.assign('ab', {length: 0}); return 'no'; }
    catch (e) { return [e.name, e.message].join('|'); }
});
t('assign-string-past-end', function () {
    let r = Object.assign('ab', {2: 'c'});
    return [r[0], r[1], r[2], r.length, Object.keys(r).join(','), desc(r, '2')].join('|');
});
t('assign-string-symbol', function () {
    let s = Symbol('s'), log = [], src = {get a(){ log.push('a'); return 1 }};
    src[s] = 2;
    let r = Object.assign('xy', src);
    let syms = Object.getOwnPropertySymbols(r);
    return [r.valueOf(), r.a, r[s], log.join(','), syms.length, syms[0] === s,
        Object.getOwnPropertyDescriptor(r, s).enumerable, keys(r)].join('|');
});
t('assign-string-rope', function () {
    let text = 'a'.repeat(8) + 'b'.repeat(8);
    let r = Object.assign(text, {x: 1});
    return [r.valueOf() === text, r.length, r[0], r[15], r.x].join('|');
});
t('assign-string-existing', function () {
    let r = Object.assign('ab', {toString: 'own'});
    return [r.toString, r.valueOf(), typeof String.prototype.toString, Object.getOwnPropertyDescriptor(r, 'toString').value].join('|');
});
t('assign-string-descriptors', function () {
    let r = Object.assign('ab', {x: 1});
    return [Object.isExtensible(r), Object.isFrozen(r), Object.isSealed(r),
        Object.getOwnPropertySymbols(r).length, desc(r, 'x'), desc(r, '1')].join('|');
});
t('assign-string-identity', function () {
    let r = Object.assign('ab', {});
    return [r !== 'ab', r == 'ab', r === r, Object.assign('ab', {}) === r].join('|');
});
t('assign-string-null-sources', function () {
    let r = Object.assign('ab', null, undefined, 5, true, Symbol('x'));
    return [r.valueOf(), Object.keys(r).join(','), Object.getOwnPropertyNames(r).join(',')].join('|');
});
"#;

const EXPECTED: &[&str] = &[
    "assign-typed:ok:{\"0\":7,\"1\":8}",
    "assign-typed-offset:ok:{\"0\":5,\"1\":6}",
    "assign-typed-extra:ok:7,8,3,4",
    "assign-typed-oob:ok:{}",
    "assign-string:ok:{\"0\":\"a\",\"1\":\"b\"}",
    "assign-symbol:ok:1,1,2",
    "assign-nonenum:ok:a",
    "assign-order:ok:1,2,b,a",
    "assign-later:ok:a,b,c:3",
    "assign-null-sources:ok:{}",
    "assign-array:ok:{\"0\":7,\"1\":8}",
    "assign-typed-frozen:TypeError|Attempted to assign to readonly property.",
    "assign-typed-noext:TypeError|Attempted to assign to readonly property.",
    "assign-index-noext:TypeError|Attempted to assign to readonly property.",
    "gopd-typed-keys:ok:0,1",
    "gopd-typed-desc:ok:7,true,true,true",
    "gopd-typed-extra:ok:0,1,x,sym:k:3:4",
    "gopd-typed-oob:ok:",
    "gopd-dataview:ok:",
    "gopd-arraybuffer:ok:",
    "gopd-order:ok:1,2,b,a,hidden:4:3:false",
    "gopd-symbol:ok:a,sym:k:2",
    "gopd-null:TypeError|null is not an object (evaluating 'Object.getOwnPropertyDescriptors(null)')",
    "gopd-undefined:TypeError|undefined is not an object (evaluating 'Object.getOwnPropertyDescriptors(undefined)')",
    "get-typed-index:ok:7,true,true,true",
    "get-typed-missing:ok:none",
    "assign-getter:ok:1,2,get a",
    "assign-getter-symbol:ok:7,1,get",
    "assign-getter-mutation:ok:a,d|1|||4|a",
    "assign-setter-inherited:ok:a,y,b,1,2,,x2",
    "assign-setter-own:ok:s4,4,5,x,y,z",
    "assign-getter-throw:ok:RangeError:a",
    "assign-setter-throw:ok:Error:set:b2:b,a",
    "assign-gc:ok:9,true",
    "assign-setter-gc:ok:8",
    "assign-multi-source:ok:1,2,3,a+b",
    "assign-ordered-visibility:ok:1,2",
    "assign-setter-order:ok:get a+set a=1+get b+set b=2",
    "assign-symbol-setter:ok:6,get+set6,1",
    "assign-proto-setter:ok:5,false",
    "assign-number-target:ok:object|true|true|1|2|a|2,true,true,true",
    "assign-boolean-target:ok:object|true|true|true|1|false|true|",
    "assign-number-symbol:ok:3|1|2|a|1|true|true|a,sym:s",
    "assign-number-symbol-getter:ok:9|s|true",
    "assign-number-negative-zero:ok:true|true|NaN",
    "assign-number-string-source:ok:a|b|0,1|",
    "assign-number-descriptors:ok:true|false|true|true|true|a|0",
    "assign-number-existing-prototype:ok:own|function|own|1",
    "assign-number-mutation:ok:1||3|a,c|a",
    "assign-number-typed-source:ok:7|8|5|0,1",
    "assign-number-identity:ok:true|true|true|false",
    "assign-symbol-target:ok:object|true|true|true|1|x|1,true,true,true",
    "assign-symbol-target-symbol-key:ok:2|1|true|2,true,true,true|sym:k",
    "assign-symbol-target-empty:ok:true||0|0",
    "assign-symbol-target-identity:ok:true|true|true|false",
    "assign-symbol-target-getter:ok:1|a",
    "assign-symbol-target-multi-source:ok:true|a|b|0,1",
    "assign-symbol-target-getter-throw:ok:RangeError:x",
    "assign-symbol-target-readonly:ok:TypeError|Attempted to assign to readonly property.",
    "assign-symbol-target-hidden:ok:1|0|{\"a\":1}",
    "assign-bigint-target:ok:object|true|true|true|1|x|1,true,true,true",
    "assign-bigint-empty:ok:true||0|0",
    "assign-bigint-symbol:ok:1|2|1|true|2,true,true,true|a,sym:k",
    "assign-bigint-identity:ok:true|true|true|false",
    "assign-bigint-inherited-setter:ok:5||up5|y",
    "assign-bigint-inherited-symbol-setter:ok:1|2|3|a+k3|a,b,y",
    "assign-bigint-throwing-setter:ok:RangeError|set|bad2",
    "assign-bigint-throwing-symbol-setter:ok:Error|sym|k",
    "assign-bigint-source-getter-throw:TypeError|get",
    "assign-bigint-shadow-valueOf:ok:own|text|function",
    "assign-bigint-hidden:ok:1|0|12",
    "assign-bigint-inherited-data:ok:3|3|1",
    "assign-bigint-inherited-readonly:ok:TypeError|Attempted to assign to readonly property.",
    "assign-bigint-inherited-getter-only:ok:TypeError|Attempted to assign to readonly property.",
    "assign-bigint-inherited-symbol-data:ok:3|3|1",
    "assign-bigint-inherited-symbol-readonly:ok:TypeError|Attempted to assign to readonly property.",
    "assign-bigint-typed-source:ok:true|7|8|0,1",
    "assign-string-target:ok:object|true|true|ab|1|0,1,length,x|0,1,x|a,false,true,false|2,false,false,false",
    "assign-string-empty:ok:|0|length|true",
    "assign-string-index-readonly:ok:TypeError|Attempted to assign to readonly property.",
    "assign-string-length-readonly:ok:TypeError|Attempted to assign to readonly property.",
    "assign-string-past-end:ok:a|b|c|2|0,1,2|c,true,true,true",
    "assign-string-symbol:ok:xy|1|2|a|1|true|true|0,1,length,a,sym:s",
    "assign-string-rope:ok:true|16|a|b|1",
    "assign-string-existing:ok:own|ab|function|own",
    "assign-string-descriptors:ok:true|false|false|0|1,true,true,true|b,false,true,false",
    "assign-string-identity:ok:true|true|true|false",
    "assign-string-null-sources:ok:ab|0,1|0,1,length",
];

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run assignment shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run assignment file")
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn assign_and_descriptors_cover_typed_sources_and_ordering() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn assign_and_descriptors_match_native() {
    let (native, lib) = native_shell();
    let native_output = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &native_output);
    assert_success("rust", &actual);
    let native_text = String::from_utf8_lossy(&native_output.stdout);
    assert_eq!(native_text.lines().collect::<Vec<_>>(), EXPECTED);
    assert_eq!(actual.stdout, native_output.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_object_assign_scripts_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "object-assign-values-order.js",
        "object-assign-enumerable.js",
        "object-assign-empty.js",
        "object-assign-self-assign.js",
        "object-assign-undefined.js",
    ] {
        let path = root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
