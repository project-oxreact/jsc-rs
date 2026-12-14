// SPDX-License-Identifier: BSD-3-Clause
// The shell compiles separate script environments, including late lexicals.
globalThis.live = 1;
function read() { return live; }
print(read());
let hits = 0;
Object.defineProperty(globalThis, "live", {
    configurable: true, get() { ++hits; gc(); return this === globalThis ? 2 : -1; }
});
print(read(), hits);
delete globalThis.live;
try { read(); } catch(e) { print(e.name); }
try { print(later); } catch(e) { print(e.name); }
let later = 3;
print(later);
with ({later: 4}) { print(later); }
function inner() { eval("var later = 5"); return later; }
print(inner());
const a = new Proxy([7], {get(t,k) {print(typeof k, String(k)); return t[k]}});
function get(k) {return a[k];}
print(get(-0), get(0n), get("0"), get(Symbol.iterator) === Array.prototype.values);
print(get({[Symbol.toPrimitive](hint) {print(hint); gc(); return 0;}}));
let order = "";
const receiver = {get run() {order += "get "; return 1;}};
try { receiver.run(order += "arg"); } catch (e) { print(order, e.name); }
const values = [1, 2, 3];
print(values.find((v,i) => {
    print(i,v);
    if (i === 0) { values[2] = 4; values.push(9); }
    return v === 4;
}));
