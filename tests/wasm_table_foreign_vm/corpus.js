// Programs for the differential tests of functions of other instances in the tables of an
// instance. Every following line is independent and prints what the pinned native shell prints.
// tests/wasm_table_foreign_vm.rs compares this engine with the recorded output, corpus.golden, and
// (ignored) with the live native shell.
// O: a provider-less owner: an own funcref table tab of 4 whose first entry is its own seven, and
// functions seven()->i32, double(i32)->i32 (which counts calls in a global), call0(i)->i32,
// call1(i,x)->i32 and call2(i,a,b)->i32 (call_indirect through tab with that signature), size(),
// grow(n) (table.grow with null), copy(d,s) (table.copy of one entry) and count().
// P: add(i32,i32)->i32, triple(i32)->i32, seven()->i32, boom(i32)->i32 (unreachable), spin(i32)
// (an endless loop), a memory of 1 to 100 pages, and a funcref table tab of 3 whose third entry, the hidden function neg(i32)->i32, no export names.
// OI: O that also imports env.f (i32)->i32 and exports callf(x) calling it, and re-exports it.
// B: imports env.back (i32)->i32 and exports g(x) = back(x) + 1 and h(x) = back(x).
function t(l,f){try{var r=f();print(l,'=>',r===undefined?'undefined':JSON.stringify(r));}catch(e){print(l,'!!',e.name+': '+e.message);}}
function churn(){for(var i=0;i<20;i++)new WebAssembly.Table({element:'externref',initial:1000000})}
function leb(n){var o=[];do{var b=n&127;n>>>=7;if(n)b|=128;o.push(b)}while(n);return o}
function utf8(s){var o=[];for(var i=0;i<s.length;i++){o.push(s.charCodeAt(i))}return o}
function nm(s){var b=utf8(s);return leb(b.length).concat(b)}
function sec(id,b){return [id].concat(leb(b.length),b)}
function vec(items){var o=leb(items.length);items.forEach(function(x){o=o.concat(x)});return o}
function mod(){var o=[0,97,115,109,1,0,0,0];for(var i=0;i<arguments.length;i++)o=o.concat(arguments[i]);return new Uint8Array(o)}
var I32=0x7f,FUN=0x70;
function typesec(ts){return sec(1,vec(ts.map(function(t){return [0x60].concat(vec(t[0].map(function(x){return [x]})),vec(t[1].map(function(x){return [x]})))})))}
function imp(m,n,desc){return nm(m).concat(nm(n),desc)}
function lim(min,max){return max===undefined?[0,min]:[1,min,max]}
function tabs(list){return sec(4,vec(list.map(function(t){return [t[0]].concat(lim(t[1],t[2]))})))}
function exp(n,k,i){return nm(n).concat([k,i])}
function body(code,locals){var b=(locals||[0]).concat(code,[0x0b]);return leb(b.length).concat(b)}
function funcs(types){return sec(3,vec(types.map(function(t){return [t]})))}
function code(bs){return sec(10,vec(bs))}
function exports(es){return sec(7,vec(es))}
function inst(b,i){return new WebAssembly.Instance(new WebAssembly.Module(b),i)}
var T=typesec([[[],[I32]],[[I32],[I32]],[[I32,I32],[I32]],[[I32,I32,I32],[I32]],[[I32],[]],[[I32,I32],[]]]);
var GCNT=sec(6,vec([[I32,1,0x41,0,0x0b]]));
var INC=[0x23,0,0x41,1,0x6a,0x24,0];
// O: function indices: 0 seven, 1 double, 2 call0, 3 call1, 4 call2, 5 size, 6 grow, 7 copy, 8 count, 9 loop1
var O=mod(T,funcs([0,1,1,2,3,0,1,5,0,1]),tabs([[FUN,4]]),GCNT,exports([exp('seven',0,0),exp('double',0,1),exp('call0',0,2),exp('call1',0,3),exp('call2',0,4),exp('size',0,5),exp('grow',0,6),exp('copy',0,7),exp('count',0,8),exp('loop1',0,9),exp('tab',1,0)]),sec(9,vec([[0,0x41,0,0x0b].concat(vec([[0]]))])),
 code([body([0x41,7]),body(INC.concat([0x20,0,0x41,2,0x6c])),body([0x20,0,0x11,0,0]),body([0x20,1,0x20,0,0x11,1,0]),body([0x20,1,0x20,2,0x20,0,0x11,2,0]),body([0xfc,0x10,0]),body([0xd0,FUN,0x20,0,0xfc,0x0f,0]),body([0x20,0,0x20,1,0x41,1,0xfc,0x0e,0,0]),body([0x23,0]),body([0x20,0,0x41,1,0x11,1,0])]));
var P=mod(T,funcs([2,1,0,1,1,1]),tabs([[FUN,3]]),sec(5,vec([lim(1,100)])),exports([exp('add',0,0),exp('triple',0,1),exp('seven',0,2),exp('boom',0,3),exp('spin',0,5),exp('tab',1,0)]),sec(9,vec([[0,0x41,0,0x0b].concat(vec([[0],[1],[4]]))])),
 code([body([0x20,0,0x20,1,0x6a]),body([0x20,0,0x41,3,0x6c]),body([0x41,7]),body([0x00]),body([0x41,0,0x20,0,0x6b]),body([0x03,0x40,0x0c,0x00,0x0b,0x20,0])]));
var OI=mod(T,sec(2,vec([imp('env','f',[0,1])])),funcs([1,2]),tabs([[FUN,2]]),exports([exp('callf',0,1),exp('call1',0,2),exp('re',0,0),exp('tab',1,0)]),sec(9,vec([[0,0x41,0,0x0b].concat(vec([[0],[1]]))])),code([body([0x20,0,0x10,0]),body([0x20,1,0x20,0,0x11,1,0])]));
var B=mod(T,sec(2,vec([imp('env','back',[0,1])])),funcs([1,1]),exports([exp('g',0,1),exp('h',0,2)]),code([body([0x20,0,0x10,0,0x41,1,0x6a]),body([0x20,0,0x10,0])]));
function o(){return inst(O).exports}
function p(){return inst(P).exports}
t('var a=o(),q=p(); a.tab.set(1,q.triple); return [a.tab.get(1)===q.triple,a.call1(1,7)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); return [a.tab.get(1)===q.triple,a.call1(1,7)]; });
t('var a=o(),q=p(); a.tab.set(1,q.add); return [a.tab.get(1)===q.add,a.call2(1,3,4)];',function(){ var a=o(),q=p(); a.tab.set(1,q.add); return [a.tab.get(1)===q.add,a.call2(1,3,4)]; });
t('var a=o(),q=p(); a.tab.set(1,q.seven); return [a.tab.get(1)===q.seven,a.call0(1)];',function(){ var a=o(),q=p(); a.tab.set(1,q.seven); return [a.tab.get(1)===q.seven,a.call0(1)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); return a.call2(1,1,2);',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); return a.call2(1,1,2); });
t('var a=o(),q=p(); a.tab.set(1,q.triple); return a.call0(1);',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); return a.call0(1); });
t('var a=o(),q=p(); a.tab.set(1,q.add); return a.call1(1,1);',function(){ var a=o(),q=p(); a.tab.set(1,q.add); return a.call1(1,1); });
t('var a=o(),q=p(); return a.call1(1,1);',function(){ var a=o(),q=p(); return a.call1(1,1); });
t('var a=o(),q=p(); return a.call1(4,1);',function(){ var a=o(),q=p(); return a.call1(4,1); });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(1,null); return [a.tab.get(1),a.call1(1,1)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(1,null); return [a.tab.get(1),a.call1(1,1)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(2,q.triple); return [a.tab.get(1)===a.tab.get(2),a.call1(2,5)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(2,q.triple); return [a.tab.get(1)===a.tab.get(2),a.call1(2,5)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(2,q.add); return [a.tab.get(1)===a.tab.get(2),a.call1(1,2),a.call2(2,5,6)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(2,q.add); return [a.tab.get(1)===a.tab.get(2),a.call1(1,2),a.call2(2,5,6)]; });
t('var a=o(),q=p(),r=p(); a.tab.set(1,q.triple); a.tab.set(2,r.triple); return [a.tab.get(1)===a.tab.get(2),a.tab.get(1)===q.triple,a.tab.get(2)===r.triple,a.call1(1,1)+a.call1(2,2)];',function(){ var a=o(),q=p(),r=p(); a.tab.set(1,q.triple); a.tab.set(2,r.triple); return [a.tab.get(1)===a.tab.get(2),a.tab.get(1)===q.triple,a.tab.get(2)===r.triple,a.call1(1,1)+a.call1(2,2)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(0,a.tab.get(1)); return [a.tab.get(0)===q.triple,a.call1(0,3)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(0,a.tab.get(1)); return [a.tab.get(0)===q.triple,a.call1(0,3)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(1,a.seven); return [a.tab.get(1)===a.seven,a.call0(1)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(1,a.seven); return [a.tab.get(1)===a.seven,a.call0(1)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); return [a.tab.get(0)===a.seven,a.call0(0)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); return [a.tab.get(0)===a.seven,a.call0(0)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.copy(3,1); return [a.tab.get(3)===q.triple,a.call1(3,2)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.copy(3,1); return [a.tab.get(3)===q.triple,a.call1(3,2)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.copy(3,1); a.tab.set(1,null); return [a.tab.get(3)===q.triple,a.call1(3,2),a.tab.get(1)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.copy(3,1); a.tab.set(1,null); return [a.tab.get(3)===q.triple,a.call1(3,2),a.tab.get(1)]; });
t('var a=o(),q=p(); return [a.tab.grow(2,q.triple),a.size(),a.tab.length,a.tab.get(4)===q.triple,a.tab.get(5)===q.triple,a.call1(5,4)];',function(){ var a=o(),q=p(); return [a.tab.grow(2,q.triple),a.size(),a.tab.length,a.tab.get(4)===q.triple,a.tab.get(5)===q.triple,a.call1(5,4)]; });
t('var a=o(),q=p(); return [a.tab.grow(1,q.add),a.tab.get(4)===q.add,a.call2(4,1,2),a.tab.get(0)===a.seven];',function(){ var a=o(),q=p(); return [a.tab.grow(1,q.add),a.tab.get(4)===q.add,a.call2(4,1,2),a.tab.get(0)===a.seven]; });
t('var a=o(),q=p(); a.tab.grow(1,q.triple); return [a.grow(1),a.tab.get(4)===q.triple,a.tab.get(5),a.size()];',function(){ var a=o(),q=p(); a.tab.grow(1,q.triple); return [a.grow(1),a.tab.get(4)===q.triple,a.tab.get(5),a.size()]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); return [a.grow(2),a.tab.get(1)===q.triple,a.call1(1,2)];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); return [a.grow(2),a.tab.get(1)===q.triple,a.call1(1,2)]; });
t('var a=o(),q=p(); var h=q.tab.get(2); a.tab.set(1,h); return [a.tab.get(1)===h,a.call1(1,5),h.name];',function(){ var a=o(),q=p(); var h=q.tab.get(2); a.tab.set(1,h); return [a.tab.get(1)===h,a.call1(1,5),h.name]; });
t('var a=o(),q=p(); var h=q.tab.get(2); a.tab.set(1,h); a.tab.set(2,q.tab.get(2)); return [a.tab.get(1)===a.tab.get(2),a.call1(2,6)];',function(){ var a=o(),q=p(); var h=q.tab.get(2); a.tab.set(1,h); a.tab.set(2,q.tab.get(2)); return [a.tab.get(1)===a.tab.get(2),a.call1(2,6)]; });
t('var a=o(),q=p(); a.tab.set(1,q.tab.get(1)); return [a.tab.get(1)===q.triple,a.call1(1,2)];',function(){ var a=o(),q=p(); a.tab.set(1,q.tab.get(1)); return [a.tab.get(1)===q.triple,a.call1(1,2)]; });
t('var a=o(),q=p(); a.tab.set(1,q.boom); return a.call1(1,1);',function(){ var a=o(),q=p(); a.tab.set(1,q.boom); return a.call1(1,1); });
t('var a=o(),q=p(); a.tab.set(1,q.boom); try{a.call1(1,1)}catch(e){} a.tab.set(1,q.triple); return [a.call1(1,3),q.add(1,2)];',function(){ var a=o(),q=p(); a.tab.set(1,q.boom); try{a.call1(1,1)}catch(e){} a.tab.set(1,q.triple); return [a.call1(1,3),q.add(1,2)]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(1,q.triple); return [a.tab.get(1)===q.triple,a.tab.length];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.set(1,q.triple); return [a.tab.get(1)===q.triple,a.tab.length]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); return [typeof a.tab.get(1),a.tab.get(1).name,a.tab.get(1).length,a.tab.get(1) instanceof Function];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); return [typeof a.tab.get(1),a.tab.get(1).name,a.tab.get(1).length,a.tab.get(1) instanceof Function]; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); return Object.keys(a);',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); return Object.keys(a); });
t('var a=o(),q=p(); q.triple.mark=1; a.tab.set(1,q.triple); return a.tab.get(1).mark;',function(){ var a=o(),q=p(); q.triple.mark=1; a.tab.set(1,q.triple); return a.tab.get(1).mark; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.get(1).mark=7; return q.triple.mark;',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); a.tab.get(1).mark=7; return q.triple.mark; });
t('var a=o(),q=p(); a.tab.set(0,q.triple); return [a.tab.get(0)===q.triple,a.tab.get(0)===a.seven,a.call1(0,2)];',function(){ var a=o(),q=p(); a.tab.set(0,q.triple); return [a.tab.get(0)===q.triple,a.tab.get(0)===a.seven,a.call1(0,2)]; });
t('var a=o(),q=p(); a.tab.set(3,q.seven); return [a.call0(3),a.call0(0)];',function(){ var a=o(),q=p(); a.tab.set(3,q.seven); return [a.call0(3),a.call0(0)]; });
t('var a=o(),q=p(); return a.tab.set(1,q.triple);',function(){ var a=o(),q=p(); return a.tab.set(1,q.triple); });
t('var a=o(),q=p(); a.tab.set(1,q.triple); return a.tab.set(5,q.triple);',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); return a.tab.set(5,q.triple); });
t('var a=o(),q=p(); a.tab.set(1,function(){});',function(){ var a=o(),q=p(); a.tab.set(1,function(){}); });
t('var a=o(),q=p(); a.tab.set(1,{});',function(){ var a=o(),q=p(); a.tab.set(1,{}); });
t('var a=o(),q=p(); a.tab.set(1,1);',function(){ var a=o(),q=p(); a.tab.set(1,1); });
t('var a=o(),q=p(); var d=inst(OI,{env:{f:q.triple}}).exports; a.tab.set(1,d.re); return [a.tab.get(1)===q.triple,a.call1(1,3)];',function(){ var a=o(),q=p(); var d=inst(OI,{env:{f:q.triple}}).exports; a.tab.set(1,d.re); return [a.tab.get(1)===q.triple,a.call1(1,3)]; });
t('var q=p(); var d=inst(OI,{env:{f:q.triple}}).exports; d.tab.set(1,q.triple); return [d.tab.get(1)===q.triple,d.tab.get(0)===q.triple,d.call1(1,3),d.call1(0,3)];',function(){ var q=p(); var d=inst(OI,{env:{f:q.triple}}).exports; d.tab.set(1,q.triple); return [d.tab.get(1)===q.triple,d.tab.get(0)===q.triple,d.call1(1,3),d.call1(0,3)]; });
t('var q=p(),r=p(); var d=inst(OI,{env:{f:q.triple}}).exports; d.tab.set(1,r.triple); return [d.tab.get(0)===q.triple,d.tab.get(1)===r.triple,d.call1(0,1),d.call1(1,1),d.callf(2)];',function(){ var q=p(),r=p(); var d=inst(OI,{env:{f:q.triple}}).exports; d.tab.set(1,r.triple); return [d.tab.get(0)===q.triple,d.tab.get(1)===r.triple,d.call1(0,1),d.call1(1,1),d.callf(2)]; });
t('var q=p(); var d=inst(OI,{env:{f:q.triple}}).exports; d.tab.set(1,d.call1); return [d.tab.get(1)===d.call1,d.call1(0,2)];',function(){ var q=p(); var d=inst(OI,{env:{f:q.triple}}).exports; d.tab.set(1,d.call1); return [d.tab.get(1)===d.call1,d.call1(0,2)]; });
t('var q=p(); var d=inst(OI,{env:{f:q.triple}}).exports; d.tab.set(1,q.add); return d.call1(1,1);',function(){ var q=p(); var d=inst(OI,{env:{f:q.triple}}).exports; d.tab.set(1,q.add); return d.call1(1,1); });
t('var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); return [a.call1(1,5),a.count()];',function(){ var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); return [a.call1(1,5),a.count()]; });
t('var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); return [a.tab.get(1)===b.g,a.call1(1,2)+a.call1(1,3),a.count()];',function(){ var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); return [a.tab.get(1)===b.g,a.call1(1,2)+a.call1(1,3),a.count()]; });
t('var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.h); return [a.call1(1,5),a.count()];',function(){ var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.h); return [a.call1(1,5),a.count()]; });
t('var a=o(),q=p(); var b=inst(B,{env:{back:a.loop1}}).exports; a.tab.set(1,b.h); return a.loop1(3);',function(){ var a=o(),q=p(); var b=inst(B,{env:{back:a.loop1}}).exports; a.tab.set(1,b.h); return a.loop1(3); });
t('var a=o(),q=p(); var b=inst(B,{env:{back:a.loop1}}).exports; a.tab.set(1,b.h); try{a.loop1(3)}catch(e){} a.tab.set(1,q.triple); return [a.loop1(4),a.count()];',function(){ var a=o(),q=p(); var b=inst(B,{env:{back:a.loop1}}).exports; a.tab.set(1,b.h); try{a.loop1(3)}catch(e){} a.tab.set(1,q.triple); return [a.loop1(4),a.count()]; });
t('var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); a.tab.set(2,b.g); return [a.call1(1,1),a.call1(2,2),a.count()];',function(){ var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); a.tab.set(2,b.g); return [a.call1(1,1),a.call1(2,2),a.count()]; });
t('var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); var f=a.tab.get(1); a=null; churn(); return [f(3),f===b.g];',function(){ var a=o(),q=p(); var b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); var f=a.tab.get(1); a=null; churn(); return [f(3),f===b.g]; });
t('var f=(function(){var a=o(),q=p(); a.tab.set(1,q.triple); return a.tab.get(1)})(); churn(); return [f(2),f.name,f.length,f instanceof Function];',function(){ var f=(function(){var a=o(),q=p(); a.tab.set(1,q.triple); return a.tab.get(1)})(); churn(); return [f(2),f.name,f.length,f instanceof Function]; });
t('var f=(function(){var a=o(),q=p(); a.tab.set(1,q.triple); return a})(); churn(); return [f.call1(1,5),f.tab.get(1).name];',function(){ var f=(function(){var a=o(),q=p(); a.tab.set(1,q.triple); return a})(); churn(); return [f.call1(1,5),f.tab.get(1).name]; });
t('var a=o(); (function(){var q=p(); a.tab.set(1,q.triple)})(); churn(); churn(); return [a.call1(1,6),a.tab.get(1).name,a.tab.get(1)===a.tab.get(1)];',function(){ var a=o(); (function(){var q=p(); a.tab.set(1,q.triple)})(); churn(); churn(); return [a.call1(1,6),a.tab.get(1).name,a.tab.get(1)===a.tab.get(1)]; });
t('var a=o(); (function(){var q=p(); a.tab.set(1,q.tab.get(2))})(); churn(); return [a.call1(1,6),a.tab.get(1).name];',function(){ var a=o(); (function(){var q=p(); a.tab.set(1,q.tab.get(2))})(); churn(); return [a.call1(1,6),a.tab.get(1).name]; });
t('var n=0; for(var i=0;i<20;i++){var a=o(),q=p(); a.tab.set(1,q.triple); n+=a.call1(1,i)} churn(); return n;',function(){ var n=0; for(var i=0;i<20;i++){var a=o(),q=p(); a.tab.set(1,q.triple); n+=a.call1(1,i)} churn(); return n; });
t('var n=0; for(var i=0;i<20;i++){var a=o(),b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); n+=a.call1(1,i)} churn(); return n;',function(){ var n=0; for(var i=0;i<20;i++){var a=o(),b=inst(B,{env:{back:a.double}}).exports; a.tab.set(1,b.g); n+=a.call1(1,i)} churn(); return n; });
t('var a=o(),q=p(); a.tab.set(1,q.triple); var s=[a.tab.get(1)]; a=null; churn(); return [s[0](5),s[0]===q.triple];',function(){ var a=o(),q=p(); a.tab.set(1,q.triple); var s=[a.tab.get(1)]; a=null; churn(); return [s[0](5),s[0]===q.triple]; });
