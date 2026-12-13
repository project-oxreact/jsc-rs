// SPDX-License-Identifier: BSD-3-Clause
const split = RegExp.prototype[Symbol.split], ss = String.prototype.split;
for (let [obj,key] of [[RegExp.prototype, Symbol.split],[String.prototype, 'split']]) {
    let d = Object.getOwnPropertyDescriptor(obj,key);
    print(d.value.name, d.value.length, d.enumerable, d.writable, d.configurable);
}
let r = /(,)|(x)/g;
r.lastIndex = 5;
let a = split.call(r, 'a,b');
print(a.length, a.join('|'), a[2] === undefined, r.lastIndex, RegExp.$1);
print(ss.apply('😀x', [/(?:)/u]).join('|'), split.call(/a/,'').length);
let log = [];
let receiver = { toString() { log.push('receiver'); return 'a,b'; } };
let limit = { valueOf() { log.push('limit'); return 2; } };
let sep = { get [Symbol.split]() { log.push('split'); return null; }, toString() { log.push('sep'); return ','; } };
print(ss.call(receiver,sep,limit).join('|'),log.join(','));
print(ss.call(receiver,{[Symbol.split](s,l){ return s === receiver && l === limit; }},limit));
log = [];
let token = {};
let part = {
    set lastIndex(i) { log.push('set',i); this.i=i; },
    get lastIndex() { log.push('get'); return {valueOf() { log.push('end'); return 3; }}; },
    get exec() {
        log.push('exec');
        return function (s) {
            log.push(this.i,s.length);
            fullGC();
            if (this.i !== 2) return null;
            return {
                get length() { log.push('length'); return 9; },
                get 1() { log.push('one', 'a:b'.split(':')[1]); return token; },
                get 2() { throw 42; }
            };
        };
    }
};
let x = {
    get constructor() {
        log.push('constructor');
        return {get [Symbol.species]() {
            log.push('species');
            return function(p,f) {log.push(p === x, f, new.target !== undefined); return part;};
        }};
    },
    get flags() { log.push('flags'); return {toString(){log.push('flags-text'); return 'u';}}; }
};
let b = split.call(x,{toString(){log.push('input');return '😀!x';}},limit);
print(b[0],b[1]===token,log.join(':'));
log=[];
print(split.call(x,'',{valueOf(){log.push('zero');return 0;}}).length,log.join(':'));
for (let ctor of [null,{[Symbol.species]:()=>{}}]) {
    try { split.call({constructor:ctor, get flags(){ throw 'out of order'; }},'s'); } catch(e){ print(e.name); }
}
let old = RegExp.prototype.exec;
try {
    RegExp.prototype.exec = function(s) { print('sticky',this.sticky,this.lastIndex); return old.call(this,s); };
    print('a:b'.split(/:/).join('|'));
} finally { RegExp.prototype.exec = old; }
