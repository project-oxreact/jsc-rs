// SPDX-License-Identifier: BSD-3-Clause
let search = RegExp.prototype[Symbol.search];
let stringSearch = String.prototype.search;
for (let [obj, key] of [[RegExp.prototype, Symbol.search], [String.prototype, 'search']]) {
    let d = Object.getOwnPropertyDescriptor(obj, key);
    print(d.value.name, d.value.length, d.writable, d.enumerable, d.configurable);
}
let re = /a/g;
re.lastIndex = 7;
print(search.call(re, 'ba'), re.lastIndex, stringSearch.apply('ba', [re]), re.lastIndex);
let log = [], pos = -0, marker = {};
let rx = {
    get lastIndex() { log.push('get'); return pos; },
    set lastIndex(v) { log.push(1 / v); pos = v; },
    get exec() {
        log.push('exec');
        return function (s) {
            log.push(this === rx, s);
            fullGC();
            return { get index() { log.push('index'); return marker; } };
        };
    }
};
let result = search.call(rx, { toString() { log.push('string'); return 'ok'; } });
print(result === marker, log.join('|'), 1 / pos);
let bad = { lastIndex: 4, exec() { this.lastIndex = 9; throw marker; } };
try { search.call(bad, 'x'); } catch (e) { print(e === marker, bad.lastIndex); }
for (let x of [null, {}, {exec() { return 1; }}]) {
    try { search.call(x, 'x'); } catch (e) { print(e.name, e.message); }
}
let receiver = { toString() { throw marker; } };
print(stringSearch.call(receiver, { [Symbol.search](v) { return receiver === v; } }));
let sticky = /b/y;
sticky.exec = 0;
sticky.lastIndex = 1;
print('ab'.search(sticky), sticky.lastIndex);
