// SPDX-License-Identifier: BSD-3-Clause
let log = [];
function record(s) { log.push(s); }
let array = [1, 2];
Object.defineProperty(array, 'join', {
    get() {
        record('get join');
        return function () { record(this === array); return 'joined'; };
    }
});
print(Symbol(array).description, Symbol.keyFor(Symbol.for(array)), log.join('|'));
print(Symbol([1, 2]).description, Object.prototype.toString.call([1, 2]));
log = [];
let key = [];
Object.defineProperty(key, 'toString', {
    get() { record('get string'); return function () { record('call string'); return {}; }; }
});
key.valueOf = function () { record('value'); return 5; };
print(Symbol.keyFor(Symbol.for(key)), log.join('|'));
log = [];
let bits = { get valueOf() {
    record('get bits');
    return function () { record('bits'); return 8; };
} };
let value = {
    get valueOf() { record('get value'); return function () { record('value'); return 7n; }; },
    get toString() { throw 0; }
};
let signed = BigInt.asIntN;
let unsigned = BigInt.asUintN;
print(signed(bits, value).toString(), unsigned(8, value).toString(), log.join('|'));
log = [];
let bad = { [Symbol.toPrimitive](hint) { record(hint); throw bits; } };
try { signed(bad, value); } catch (e) { print(e === bits, log.join('|')); }
