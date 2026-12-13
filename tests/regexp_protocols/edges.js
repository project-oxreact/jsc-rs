// SPDX-License-Identifier: BSD-3-Clause
let r = /a/;
r[Symbol.search] = null;
r[Symbol.match] = undefined;
r.toString = function() { print("convert"); return 'b'; };
print('ab'.search(r), 'ab'.match(r)[0]);
let search=RegExp.prototype[Symbol.search], match=RegExp.prototype[Symbol.match];
let split=RegExp.prototype[Symbol.split];
let p = {get [Symbol.match]() {print('match?'); return true;}, get source(){print('source'); return ':';}, flags:''};
print(split.call(p,'a:b').join('|'));
let q = /,/;
Object.defineProperty(q, Symbol.match, { get(){print('branded');return false;} });
print('a,b'.split(q).join('|'));
let trace = [];
let x = /a/g;
let original=RegExp.prototype.exec;
try {
    print('aba'.split(x, {valueOf() {
        RegExp.prototype.exec=function(s){trace.push(this.lastIndex);return original.call(this,s);};
        return -1;
    }}).join(':'), trace.join(','));
} finally { RegExp.prototype.exec=original; }
let opaque = {};
let it = {exec(){return null;},set lastIndex(i){throw opaque;}};
let pattern = {constructor:{[Symbol.species]:function(){return it;}},flags:'y'};
print(split.call(pattern,'').length);
try { split.call(pattern,'abc'); } catch(e) {print('setter',e===opaque);}
let strict = /x/g;
Object.defineProperty(strict,'lastIndex',{writable:false});
try { print(search.call(strict,'x')); } catch(e) { print(e.name); }
let marker = {valueOf(){throw opaque;}};
for (let fn of [match,search,split]) {
    try {fn.call(null, 'x');} catch(e) {print(e.name);}
}
try { split.call(/a/,'a',marker); } catch(e) {print('limit',e===opaque);}
print(match.bind(/(?:)/gu)('😀!').length);
let other = $.createRealm().global;
let array = other.RegExp.prototype[Symbol.split].call(/,/, 'a,b');
print(array instanceof other.Array, array instanceof Array, array.join(':'));
let values = other.String.prototype.match.call('aa', /a/g);
print(values instanceof other.Array, values instanceof Array, values.join(':'));
