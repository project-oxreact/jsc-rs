// SPDX-License-Identifier: BSD-3-Clause
const all = RegExp.prototype[Symbol.matchAll], stringAll = String.prototype.matchAll;
for (let [o,k] of [[RegExp.prototype,Symbol.matchAll],[String.prototype,'matchAll']]) {
    let d = Object.getOwnPropertyDescriptor(o,k);
    print(d.value === o[k], d.value.name, d.value.length, d.writable, d.enumerable, d.configurable);
    try { d.value.call(null,'a'); } catch(e) { print(e.name,e.message); }
}
let r = /(?<x>a)/dg, log = [];
r.lastIndex = { valueOf(){log.push('index'); fullGC(); return 1.9;} };
let iter = stringAll.apply('aba',[r]);
print(log.join(','), typeof r.lastIndex);
r.lastIndex = 77;
let found = iter.next().value;
print(found.groups.x, found.index, found.input, found.indices[1].join(','), r.lastIndex, iter.next().done);
let single = all.call(/a/,'aa');
print(single.next().value.index,single.next().done);
let nonGlobal = /b/;
nonGlobal[Symbol.match] = false;
print(stringAll.call('bb',nonGlobal).next().value[0]);
let flags = /a/g;
Object.defineProperty(flags,'global',{get(){log.push('global');return true;}});
let lazy = 'a'.matchAll(flags);
print(log.join(','), lazy.next().done);
let receiver = {toString(){throw 'eager';}};
let pat = {get [Symbol.match](){log.push('match');return true;},
    get flags(){log.push('flags');return {toString(){log.push('text');return 'g';}};},
    get [Symbol.matchAll](){log.push('method');return function(o){return this===pat && o===receiver;};}};
log=[];
print(stringAll.call(receiver,pat),log.join(','));
let z = /x/g;
z[Symbol.matchAll]=null;
z.toString=function(){return 'z';};
print('zx'.matchAll(z).next().value[0]);
let save=RegExp.prototype[Symbol.matchAll];
try {
    RegExp.prototype[Symbol.matchAll]=function(s){return [this.source,this.flags,s].join('|');};
    print(stringAll.bind('abc')('b'), 'abc'.matchAll(/c/g));
} finally { RegExp.prototype[Symbol.matchAll]=save; }
let u = all.call(/(?:)/gu,'A😀');
print(u.next().value.index,u.next().value.index,u.next().value.index,u.next().done);
