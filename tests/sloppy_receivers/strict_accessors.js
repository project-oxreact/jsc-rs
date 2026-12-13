// SPDX-License-Identifier: BSD-3-Clause
let saved;
Object.defineProperty(Object.prototype, 'field', {
    get() { 'use strict'; return this; },
    set(v) { 'use strict'; saved = [this, v]; }
});
function assign(x, v) { 'use strict'; x.field = v; }
for (let x of [1, 'ab', true, 9n, Symbol()]) {
    let arg = {};
    assign(x, arg);
    print(typeof x, x.field === x, saved[0] === x, saved[1] === arg);
}
Object.defineProperty(String.prototype, '0', { set(v) { print('setter', this.valueOf(), v); } });
'ab'[0] = 1;
''[0] = 2;
function index(s) { 'use strict'; s[0] = 3; }
try { index('ab'); } catch (e) { print(e instanceof TypeError); }
Object.defineProperty(Object.prototype, '__proto__', { get() { return this; } });
print((1).__proto__ instanceof Number, (1).__proto__.valueOf());
