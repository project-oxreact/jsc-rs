// SPDX-License-Identifier: BSD-3-Clause
let g = createGlobalObject();
let foreign = g.eval('(function() { return this; })');
for (let [x, C] of [[1, g.Number], ['ab', g.String], [true, g.Boolean],
                    [3n, g.BigInt], [Symbol('s'), g.Symbol]]) {
    let a = foreign.call(x);
    print(typeof x, a.valueOf() === x, Object.getPrototypeOf(a) === C.prototype, a instanceof C);
}
print(foreign.call(null) === g, foreign.apply(undefined) === g);
function local() { return this; }
print(Object.getPrototypeOf(local.call(g.Symbol())) === Symbol.prototype);
