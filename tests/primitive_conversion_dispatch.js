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

let view = new Uint8Array([1, 2]);
let tag = Object.prototype.toString;
print(String(view), view + '', tag.call(view), view.toString(), Symbol(view).description);
log = [];
Object.defineProperty(view, 'join', { get() {
    record('get join');
    return function () { record('join'); return '42'; };
} });
print(String(view), +view, Symbol(view).description, log.join('|'));
let wide = new BigInt64Array([5n]);
print(signed(8, wide).toString(), String(wide), +wide, wide + 1);
log = [];
let tagged = { get [Symbol.toStringTag]() { record('tag'); return 'custom'; } };
print(String(tagged), Symbol(tagged).description, log.join('|'));
Object.defineProperty(tagged, Symbol.toStringTag, { get() { throw tagged; } });
try { String(tagged); } catch (e) { print(e === tagged); }

let bytes = Uint8Array;
let foreign = createGlobalObject();
let decoded = foreign.Uint8Array.fromHex('02');
print(bytes.fromHex('ff')[0], bytes.fromBase64('TQ==')[0],
      decoded instanceof foreign.Uint8Array, decoded instanceof Uint8Array);
log = [];
let local = { get fromHex() {
    record('get');
    return function (v) { record('call'); return v; };
} };
function arg() { record('arg'); return 3; }
print(local.fromHex(arg()), log.join('|'));
bytes.fromHex = s => s + '!';
print(bytes.fromHex('aa'));
