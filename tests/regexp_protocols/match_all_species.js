// SPDX-License-Identifier: BSD-3-Clause
let all = RegExp.prototype[Symbol.matchAll], log = [], count = 0, cursor;
let token = { get 0() { log.push('zero'); fullGC(); return { toString() { log.push('empty'); return ''; } }; } };
let target = {
    get lastIndex() { log.push('read'); return {valueOf(){log.push('position');return cursor;}}; },
    set lastIndex(v) { log.push('write',v); cursor = v; },
    get exec() {
        log.push('lookup');
        return function(s) {
            log.push(this===target, s.length, cursor);
            if (++count > 2) return null;
            return token;
        };
    }
};
function Factory(p,flags) {
    log.push(new.target === Factory,p===rx, flags, arguments.length);
    return target;
}
let rx = {
    get constructor() { log.push('constructor'); return {get [Symbol.species]() {log.push('species'); return Factory;}}; },
    get flags() { log.push('flags'); return {toString(){log.push('text');return 'gv';}}; },
    get lastIndex() { log.push('index'); return {valueOf(){log.push('value');return -3;}}; }
};
let it = all.call(rx,{toString(){log.push('input');return '😀!';}});
print('create', log.join('|'));
log = [];
print('lazy', it.next().value===token, it.next().value===token, it.next().done,it.next().done);
print(log.join('|'));
let once = { get 0(){throw 'unreachable';} };
let single = { flags:'',constructor:{[Symbol.species]:function(){return {exec(){return once;}};}} };
let one = all.call(single,'a');
print(one.next().value===once,one.next().done);
let marker = {};
for (let ctor of [null,{[Symbol.species]:()=>{}},{[Symbol.species]:function(){throw marker;}},
    {[Symbol.species]:function(){return Object.freeze({});}}]) {
    let seen = [];
    try {
        all.call({constructor:ctor, get flags(){seen.push('flags');return 'g';},
            get lastIndex(){seen.push('index');return 2;}}, 'x');
    } catch(e) { print((e===marker?'marker':e.name)+'|'+seen.join(',')); }
}
let original = /a/g;
original.constructor = { [Symbol.species]: function(p,f){ print('flags',f); return /a/g; } };
original.lastIndex = {valueOf(){throw marker;}};
try { 'abc'.matchAll(original); } catch(e){print(e===marker);}
let fake = { [Symbol.match]:true, get source(){print('source');return 'a';}, flags:'g',lastIndex:1 };
print(all.call(fake,'aba').next().value.index);
