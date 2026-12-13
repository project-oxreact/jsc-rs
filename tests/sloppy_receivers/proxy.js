// SPDX-License-Identifier: BSD-3-Clause
function f() { return this; }
let p = new Proxy(f, {
    apply(target, receiver, args) {
        print('trap', typeof receiver);
        return Reflect.apply(target, receiver, args);
    }
});
let a = p.call(2), b = p.bind(2)();
print(a.valueOf(), a !== b);
let log = [];
[2, 3].forEach(function() { log.push(this); }, 1);
print(log.length, typeof log[0], log[0] !== log[1]);
let g = createGlobalObject();
let q = g.eval('(function() { return this; })');
print([1].map(q, 2)[0] instanceof g.Number);
let o = { m() { return this; }, s() { 'use strict'; return this; } };
class C { m() { return this; } }
print(typeof o.m.call(2), typeof o.s.call(2), typeof C.prototype.m.call(2));
