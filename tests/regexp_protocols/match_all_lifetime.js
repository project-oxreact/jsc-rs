// SPDX-License-Identifier: BSD-3-Clause
let all = RegExp.prototype[Symbol.matchAll];
function make(exec,flags) {
    function Factory() { return {exec}; }
    return all.call({flags,constructor:{[Symbol.species]:Factory}},'😀q');
}
function cycle() {
    let captured = { label:'outer' }, n = 0, it;
    it = make(function(s) {
        fullGC();
        if (++n > 1) return null;
        print('inner',it.next().done);
        return {get 0(){fullGC(); return captured.label;}, input:s};
    },'gu');
    return it;
}
let it = cycle();
fullGC();
let item = it.next();
print(item.done, item.value[0], item.value.input, it.next().done);
let marker = {}, count = 0;
let retry = make(function() {
    switch(++count) {
    case 1:return 1;
    case 2:return {get 0(){throw marker;}};
    case 3:return [{toString(){fullGC(); throw marker;}}];
    case 4:this.lastIndex={valueOf(){throw marker;}};return [''];
    case 5:return ['ok'];
    default:return null;
    }
},'g');
let step = retry.next.bind(retry);
for(let i=0;i<6;++i) {
    try { let v=step(); print(i,v.done,v.done?'done':v.value[0]); }
    catch(e){ print(i,e===marker?'marker':e.name); }
}
let pos=0;
let vals = make(function(){
    if (++pos>3) return null;
    return [String(this.lastIndex)];
},'g');
print(Array.from(vals, m => {fullGC();return m[0];}).join(':'));
let idx=0;
let loop = make(function(){
    if (++idx>3) return null;
    print('position',this.lastIndex);
    return [''];
},'gu');
for(let m of loop) { fullGC(); if(idx>3)break; }
let g=$.createRealm().global;
let cross=g.RegExp.prototype[Symbol.matchAll].call(/a/g,'a');
let localNext='a'.matchAll(/a/g).next;
let first = localNext.call(cross);
print(Object.getPrototypeOf(first)===Object.prototype,first.value instanceof Array,first.value.index);
let foreignNext=cross.next;
let last=foreignNext.call(cross);
print(Object.getPrototypeOf(last)===g.Object.prototype, last.done);
