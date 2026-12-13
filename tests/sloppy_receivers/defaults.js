// SPDX-License-Identifier: BSD-3-Clause
let key = 'abc';
let o = { [key](a = this) { return [a, this, () => this]; } };
let a = o.abc.call(3);
print(typeof a[0], a[0] === a[1], a[0] === a[2]());
let f = Function("return this");
print(typeof f.call(1));
let base = { x() { 'use strict'; return this; } };
let q = { __proto__: base, m() { return super.x(); } };
print(typeof q.m.call(1));
let fn = (function() { return eval('()=>this'); }).call(1);
print(typeof fn());
let get = Object.getOwnPropertyDescriptor({ get x() { return this; } }, 'x').get;
print(typeof get.call(true));
