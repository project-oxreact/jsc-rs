// SPDX-License-Identifier: BSD-3-Clause
let source = /(a)/g, it = 'aba'.matchAll(source);
let proto = Object.getPrototypeOf(it), next = proto.next;
let d = Object.getOwnPropertyDescriptor(proto, 'next');
print(next.name, next.length, d.writable, d.enumerable, d.configurable, next === d.value);
print(it[Symbol.iterator]() === it, it[Symbol.toStringTag], it instanceof Iterator);
for (let bad of [null, {}, Object.create(proto), new Proxy(it, {})]) {
    try { next.call(bad); } catch(e) { print(e.name, e.message); }
}
let first = next.call(it);
print(first.value[1], first.done, first.value.index, RegExp.$1);
let exec = RegExp.prototype.exec, calls = 0, seen;
try {
    RegExp.prototype.exec = function(s) {
        print('exec', ++calls, s, this !== source, this.lastIndex);
        seen = this;
        fullGC();
        return exec.call(this,s);
    };
    print(calls, Reflect.apply(next,it,[]).value.index, seen.lastIndex, source.lastIndex);
    seen.exec = function() { throw 41; };
    try { it.next(); } catch(e) { print('throw',e); }
    seen.exec = function(s) { print('empty', s); return ['']; };
    print(next.call(it).done, seen.lastIndex);
    seen.exec = function() { return null; };
    print(next.call(it).done);
    seen.exec = function() { throw 'unreachable'; };
    print(next.call(it).done, next.call(it) !== next.call(it));
} finally { RegExp.prototype.exec = exec; }
let b = 'abc'.matchAll(/./g);
let old = Object.getOwnPropertyDescriptor(RegExp.prototype,'exec');
try {
    Object.defineProperty(RegExp.prototype, 'exec', { configurable:true, get() {
        print('lookup');
        Object.defineProperty(RegExp.prototype,'exec',old);
        return function(s){ this.lastIndex = 2; fullGC(); return ['custom']; };
    }});
    print([...b].map(m=>m[0]).join('|'));
} finally { Object.defineProperty(RegExp.prototype,'exec',old); }
