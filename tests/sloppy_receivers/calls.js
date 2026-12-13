// SPDX-License-Identifier: BSD-3-Clause
function sloppy() { return this; }
function strict() { 'use strict'; return this; }
for (let x of [1, 'hi', false, 42n, Symbol('s')]) {
    let a = sloppy.call(x);
    let b = sloppy.apply(x, []);
    let c = Reflect.apply(sloppy, x, []);
    let d = sloppy.bind(x)();
    print(typeof x, typeof a, a.valueOf() === x, a !== b, b !== c, c !== d,
          strict.call(x) === x, Object.getPrototypeOf(a) === Object.getPrototypeOf(Object(x)));
}
print(sloppy.call(null) === globalThis, sloppy.apply() === globalThis);
