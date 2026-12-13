// SPDX-License-Identifier: BSD-3-Clause
let match = RegExp.prototype[Symbol.match], sm = String.prototype.match;
for (let [obj,key] of [[RegExp.prototype, Symbol.match],[String.prototype, 'match']]) {
    let d = Object.getOwnPropertyDescriptor(obj,key);
    print(d.value.name, d.value.length, d.enumerable, d.writable, d.configurable);
}
print(sm.call('baa', /a/g).join('|'), match.call(/a/g, 'b'));
let r = /(?:)/gu;
print(match.call(r, 'A😀').length, r.lastIndex, 'A😀'.match(/(?:)/g).length);
let m = match.call(/(a)(b)?/d, 'xa');
print(m.index, m.input, m[1], m[2], m.indices[1].join('-'));
let last = { valueOf() { print('coerce'); return 1; } };
let single = /a/y;
single.lastIndex = last;
print(match.call(single, 'ba').index, single.lastIndex);
let log = [], count = 0;
let x = {
    get flags() { log.push('flags'); return { toString() { log.push('flags text'); return 'gu'; } }; },
    get exec() {
        log.push('get exec');
        return function (s) {
            fullGC();
            log.push(this.lastIndex, s.length);
            if (++count > 2) return null;
            return { get 0() { log.push('get 0'); return { toString() { log.push('text'); return ''; } }; } };
        };
    }
};
print(match.call(x, { toString() { log.push('input'); return '😀!'; } }).length, log.join('|'));
let token = {};
print(match.call({ flags:'', exec() { return token; } }, 'x') === token);
let frozen = Object.freeze(/x/g);
try { match.call(frozen, 'x'); } catch(e) { print(e.name); }
let a = /a/g;
a.exec = function(s) { delete this.exec; return ['nested:' + 'ab'.search(/b/)]; };
print(sm.call('a',a).join('|'));
