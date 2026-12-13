// Programs for the funcref half of the WebAssembly.Table differential tests. Every following line
// is independent and prints what the pinned native shell prints. tests/wasm_table_vm.rs compares
// this engine with the recorded output, funcref.golden, and (ignored) with the live native shell.
// F: exports an own funcref table of 4 (twice, as tab and tab2) holding the functions 0, 1 and
// 4 (which no export names), and functions over it: seven, inc, callind (call_indirect through
// the table), size, tgrow, setinc (table.set with ref.func), clear, isnull.
// FM: an own funcref table of 2 with a maximum of 3. IMPF: imports a funcref table.
function t(l,f){try{var r=f();print(l,'=>',r===undefined?'undefined':JSON.stringify(r));}catch(e){print(l,'!!',e.name+': '+e.message);}}
function leb(n){var o=[];do{var b=n&127;n>>>=7;if(n)b|=128;o.push(b)}while(n);return o}
function utf8(s){var o=[];for(var i=0;i<s.length;i++){o.push(s.charCodeAt(i))}return o}
function nm(s){var b=utf8(s);return leb(b.length).concat(b)}
function sec(id,b){return [id].concat(leb(b.length),b)}
function vec(items){var o=leb(items.length);items.forEach(function(x){o=o.concat(x)});return o}
function mod(){var o=[0,97,115,109,1,0,0,0];for(var i=0;i<arguments.length;i++)o=o.concat(arguments[i]);return new Uint8Array(o)}
var I32=0x7f,EXT=0x6f,FUN=0x70;
function typesec(ts){return sec(1,vec(ts.map(function(t){return [0x60].concat(vec(t[0].map(function(x){return [x]})),vec(t[1].map(function(x){return [x]})))})))}
function imp(m,n,desc){return nm(m).concat(nm(n),desc)}
function lim(min,max){return max===undefined?[0,min]:[1,min,max]}
function tabs(list){return sec(4,vec(list.map(function(t){return [t[0]].concat(lim(t[1],t[2]))})))}
function exp(n,k,i){return nm(n).concat([k,i])}
function body(code,locals){var b=(locals||[0]).concat(code,[0x0b]);return leb(b.length).concat(b)}
function funcs(types){return sec(3,vec(types.map(function(t){return [t]})))}
function code(bs){return sec(10,vec(bs))}
function exports(es){return sec(7,vec(es))}
function impTable(m,n,ref,min,max){return imp(m,n,[1,ref].concat(lim(min,max)))}
function inst(b,i){return new WebAssembly.Instance(new WebAssembly.Module(b),i)}
function TB(n,i){return new WebAssembly.Table({element:'externref',initial:n},i)}
var TY=typesec([[[],[I32]],[[I32],[I32]],[[I32],[]]]);
var FEL=sec(9,vec([[0,0x41,0,0x0b].concat(vec([[0],[1],[4]]))]));
var F=mod(TY,funcs([0,1,1,0,0,1,2,2,1,2]),tabs([[FUN,4]]),exports([exp('seven',0,0),exp('inc',0,1),exp('tab',1,0),exp('tab2',1,0),exp('callind',0,2),exp('size',0,3),exp('tgrow',0,5),exp('setinc',0,6),exp('clear',0,7),exp('isnull',0,8),exp('setseven',0,9)]),FEL,code([body([0x41,7]),body([0x20,0,0x41,1,0x6a]),body([0x20,0,0x11,0,0]),body([0xfc,0x10,0]),body([0x41,5]),body([0xd0,FUN,0x20,0,0xfc,0x0f,0]),body([0x20,0,0xd2,1,0x26,0]),body([0x20,0,0xd0,FUN,0x26,0]),body([0x20,0,0x25,0,0xd1]),body([0x20,0,0xd2,0,0x26,0])]));
var FM=mod(TY,funcs([0,0]),tabs([[FUN,2,3]]),exports([exp('seven',0,0),exp('tab',1,0)]),sec(9,vec([[0,0x41,0,0x0b].concat(vec([[0]]))])),code([body([0x41,7]),body([0x41,8])]));
var IMPF=mod(sec(2,vec([impTable('env','t',FUN,1)])));
function E(){return inst(F).exports}
function FT(n,i){var d={element:'funcref',initial:n};return arguments.length>1?new WebAssembly.Table(d,i):new WebAssembly.Table(d)}
t('return E().tab.length;',function(){ return E().tab.length; });
t('return E().tab2.length;',function(){ return E().tab2.length; });
t('var e=E(); return e.tab===e.tab2;',function(){ var e=E(); return e.tab===e.tab2; });
t('var e=E(); return e.tab===e.tab;',function(){ var e=E(); return e.tab===e.tab; });
t('var e=E(); return e.tab.get(0)===e.seven;',function(){ var e=E(); return e.tab.get(0)===e.seven; });
t('var e=E(); return e.tab.get(1)===e.inc;',function(){ var e=E(); return e.tab.get(1)===e.inc; });
t('var e=E(); return e.tab.get(0)===e.inc;',function(){ var e=E(); return e.tab.get(0)===e.inc; });
t('var e=E(); return e.tab.get(0)===e.tab.get(0);',function(){ var e=E(); return e.tab.get(0)===e.tab.get(0); });
t('var e=E(); var h=e.tab.get(2); return [typeof h,h.name,h.length,h(),h===e.tab.get(2)];',function(){ var e=E(); var h=e.tab.get(2); return [typeof h,h.name,h.length,h(),h===e.tab.get(2)]; });
t('var e=E(); return [e.seven.name,e.seven.length,e.inc.name,e.inc.length,e.tab.get(2).name,e.tab.get(2).length];',function(){ var e=E(); return [e.seven.name,e.seven.length,e.inc.name,e.inc.length,e.tab.get(2).name,e.tab.get(2).length]; });
t('return E().tab.get(3);',function(){ return E().tab.get(3); });
t('var e=E(); return e.tab.get(1)(4);',function(){ var e=E(); return e.tab.get(1)(4); });
t('var e=E(); return e.tab.get(0)()+e.tab.get(2)();',function(){ var e=E(); return e.tab.get(0)()+e.tab.get(2)(); });
t('return E().tab.get(4);',function(){ return E().tab.get(4); });
t('return E().tab.get(-1);',function(){ return E().tab.get(-1); });
t('return E().tab.get(4294967295);',function(){ return E().tab.get(4294967295); });
t('return E().tab.get("1")===E().inc;',function(){ return E().tab.get("1")===E().inc; });
t('var e=E(); return e.tab.get("1")===e.inc;',function(){ var e=E(); return e.tab.get("1")===e.inc; });
t('return E().tab.get();',function(){ return E().tab.get(); });
t('var e=E(); return e.tab.get(1.5)===e.inc;',function(){ var e=E(); return e.tab.get(1.5)===e.inc; });
t('return E().tab.get(NaN);',function(){ return E().tab.get(NaN); });
t('return E().tab.get({});',function(){ return E().tab.get({}); });
t('return E().tab.get(Symbol());',function(){ return E().tab.get(Symbol()); });
t('var e=E(); return [e.callind(0),e.callind(2)];',function(){ var e=E(); return [e.callind(0),e.callind(2)]; });
t('return E().callind(0);',function(){ return E().callind(0); });
t('return E().callind(2);',function(){ return E().callind(2); });
t('return E().callind(3);',function(){ return E().callind(3); });
t('return E().callind(9);',function(){ return E().callind(9); });
t('return E().callind(1);',function(){ return E().callind(1); });
t('var e=E(); e.tab.set(3,e.seven); return [e.tab.get(3)===e.seven,e.callind(3)];',function(){ var e=E(); e.tab.set(3,e.seven); return [e.tab.get(3)===e.seven,e.callind(3)]; });
t('var e=E(); e.tab.set(3,e.tab.get(2)); return [e.tab.get(3)===e.tab.get(2),e.callind(3)];',function(){ var e=E(); e.tab.set(3,e.tab.get(2)); return [e.tab.get(3)===e.tab.get(2),e.callind(3)]; });
t('var e=E(); e.tab.set(0,e.tab.get(1)); return [e.tab.get(0)===e.inc,e.tab.get(1)===e.inc];',function(){ var e=E(); e.tab.set(0,e.tab.get(1)); return [e.tab.get(0)===e.inc,e.tab.get(1)===e.inc]; });
t('var e=E(); e.tab.set(0,null); return [e.tab.get(0),e.isnull(0),e.isnull(1)];',function(){ var e=E(); e.tab.set(0,null); return [e.tab.get(0),e.isnull(0),e.isnull(1)]; });
t('var e=E(); e.tab.set(0,null); return e.callind(0);',function(){ var e=E(); e.tab.set(0,null); return e.callind(0); });
t('var e=E(); e.tab.set(3,e.seven); e.tab.set(3); return [e.tab.get(3),e.isnull(3)];',function(){ var e=E(); e.tab.set(3,e.seven); e.tab.set(3); return [e.tab.get(3),e.isnull(3)]; });
t('var e=E(); e.tab.set(3,e.seven); e.tab.set(3,null); return e.isnull(3);',function(){ var e=E(); e.tab.set(3,e.seven); e.tab.set(3,null); return e.isnull(3); });
t('var e=E(); e.tab.set(1,e.seven); return e.callind(1);',function(){ var e=E(); e.tab.set(1,e.seven); return e.callind(1); });
t('var e=E(); return e.tab.set(0,e.seven);',function(){ var e=E(); return e.tab.set(0,e.seven); });
t('var e=E(); e.tab.set(0,function(){});',function(){ var e=E(); e.tab.set(0,function(){}); });
t('var e=E(); e.tab.set(0,1);',function(){ var e=E(); e.tab.set(0,1); });
t('var e=E(); e.tab.set(0,undefined);',function(){ var e=E(); e.tab.set(0,undefined); });
t('var e=E(); e.tab.set(0,{});',function(){ var e=E(); e.tab.set(0,{}); });
t('var e=E(); e.tab.set(0,"x");',function(){ var e=E(); e.tab.set(0,"x"); });
t('var e=E(); e.tab.set(0,Symbol());',function(){ var e=E(); e.tab.set(0,Symbol()); });
t('var e=E(); e.tab.set(0,e.tab);',function(){ var e=E(); e.tab.set(0,e.tab); });
t('var e=E(); e.tab.set(4,e.seven);',function(){ var e=E(); e.tab.set(4,e.seven); });
t('var e=E(); e.tab.set(4,{});',function(){ var e=E(); e.tab.set(4,{}); });
t('var e=E(); e.tab.set(-1,e.seven);',function(){ var e=E(); e.tab.set(-1,e.seven); });
t('var e=E(); e.tab.set({},e.seven);',function(){ var e=E(); e.tab.set({},e.seven); });
t('var e=E(); e.tab.set();',function(){ var e=E(); e.tab.set(); });
t('var e=E(); e.setseven(3); return [e.tab.get(3)===e.seven,e.callind(3)];',function(){ var e=E(); e.setseven(3); return [e.tab.get(3)===e.seven,e.callind(3)]; });
t('var e=E(); e.setinc(0); return [e.tab.get(0)===e.inc,e.tab.get(0)===e.tab.get(1)];',function(){ var e=E(); e.setinc(0); return [e.tab.get(0)===e.inc,e.tab.get(0)===e.tab.get(1)]; });
t('var e=E(); e.setseven(1); return [e.tab.get(1)===e.seven,e.callind(1)];',function(){ var e=E(); e.setseven(1); return [e.tab.get(1)===e.seven,e.callind(1)]; });
t('var e=E(); e.clear(1); return [e.tab.get(1),e.isnull(1)];',function(){ var e=E(); e.clear(1); return [e.tab.get(1),e.isnull(1)]; });
t('var e=E(); e.tab.set(3,e.seven); e.clear(3); return e.tab.get(3);',function(){ var e=E(); e.tab.set(3,e.seven); e.clear(3); return e.tab.get(3); });
t('var e=E(); return e.tab.grow(0);',function(){ var e=E(); return e.tab.grow(0); });
t('var e=E(); return [e.tab.grow(2),e.tab.length,e.size()];',function(){ var e=E(); return [e.tab.grow(2),e.tab.length,e.size()]; });
t('var e=E(); e.tab.grow(2); return [e.tab.get(4),e.tab.get(5),e.isnull(5)];',function(){ var e=E(); e.tab.grow(2); return [e.tab.get(4),e.tab.get(5),e.isnull(5)]; });
t('var e=E(); e.tab.grow(2,e.seven); return [e.tab.get(4)===e.seven,e.tab.get(5)===e.seven,e.callind(5)];',function(){ var e=E(); e.tab.grow(2,e.seven); return [e.tab.get(4)===e.seven,e.tab.get(5)===e.seven,e.callind(5)]; });
t('var e=E(); e.tab.grow(1,e.tab.get(2)); return [e.tab.get(4)===e.tab.get(2),e.callind(4)];',function(){ var e=E(); e.tab.grow(1,e.tab.get(2)); return [e.tab.get(4)===e.tab.get(2),e.callind(4)]; });
t('var e=E(); e.tab.grow(1,null); return e.tab.get(4);',function(){ var e=E(); e.tab.grow(1,null); return e.tab.get(4); });
t('var e=E(); e.tab.grow(1,undefined);',function(){ var e=E(); e.tab.grow(1,undefined); });
t('var e=E(); e.tab.grow(1,{});',function(){ var e=E(); e.tab.grow(1,{}); });
t('var e=E(); e.tab.grow(1,5);',function(){ var e=E(); e.tab.grow(1,5); });
t('var e=E(); e.tab.grow(1,e.seven); return [e.size(),e.tab.length,e.tab.get(4)===e.seven];',function(){ var e=E(); e.tab.grow(1,e.seven); return [e.size(),e.tab.length,e.tab.get(4)===e.seven]; });
t('var e=E(); return [e.tgrow(3),e.tab.length,e.size(),e.tab.get(6),e.isnull(6)];',function(){ var e=E(); return [e.tgrow(3),e.tab.length,e.size(),e.tab.get(6),e.isnull(6)]; });
t('var e=E(); e.tgrow(2); e.tab.set(5,e.seven); return [e.tab.get(5)===e.seven,e.callind(5)];',function(){ var e=E(); e.tgrow(2); e.tab.set(5,e.seven); return [e.tab.get(5)===e.seven,e.callind(5)]; });
t('var e=E(); e.tab.grow(1); return e.tgrow(1);',function(){ var e=E(); e.tab.grow(1); return e.tgrow(1); });
t('var e=E(); return e.tab.grow(-1);',function(){ var e=E(); return e.tab.grow(-1); });
t('var e=E(); return e.tab.grow(4294967295);',function(){ var e=E(); return e.tab.grow(4294967295); });
t('var e=E(); return e.tab.grow("2");',function(){ var e=E(); return e.tab.grow("2"); });
t('var e=E(); return e.tab.grow();',function(){ var e=E(); return e.tab.grow(); });
t('var e=E(); return e.tab.grow({});',function(){ var e=E(); return e.tab.grow({}); });
t('var e=E(); return [e.tab.grow(1),e.tab.grow(1),e.tab.length];',function(){ var e=E(); return [e.tab.grow(1),e.tab.grow(1),e.tab.length]; });
t('var e=inst(FM).exports; return [e.tab.length,e.tab.get(0)===e.seven,e.tab.get(1)];',function(){ var e=inst(FM).exports; return [e.tab.length,e.tab.get(0)===e.seven,e.tab.get(1)]; });
t('var e=inst(FM).exports; return [e.tab.grow(1),e.tab.length];',function(){ var e=inst(FM).exports; return [e.tab.grow(1),e.tab.length]; });
t('var e=inst(FM).exports; return e.tab.grow(2);',function(){ var e=inst(FM).exports; return e.tab.grow(2); });
t('var e=inst(FM).exports; e.tab.grow(1,e.seven); return [e.tab.get(2)===e.seven,e.tab.grow(0)];',function(){ var e=inst(FM).exports; e.tab.grow(1,e.seven); return [e.tab.get(2)===e.seven,e.tab.grow(0)]; });
t('var e=inst(FM).exports; e.tab.set(1,e.tab.get(0)); return e.tab.get(1)===e.seven;',function(){ var e=inst(FM).exports; e.tab.set(1,e.tab.get(0)); return e.tab.get(1)===e.seven; });
t('var e=inst(FM).exports; e.tab.set(2,e.seven);',function(){ var e=inst(FM).exports; e.tab.set(2,e.seven); });
t('var a=E(),b=E(); return [a.seven===b.seven,a.tab===b.tab,a.tab.get(0)===b.tab.get(0)];',function(){ var a=E(),b=E(); return [a.seven===b.seven,a.tab===b.tab,a.tab.get(0)===b.tab.get(0)]; });
t('var a=E(),b=E(); a.tab.set(0,null); return [b.tab.get(0)===b.seven,a.tab.get(0)];',function(){ var a=E(),b=E(); a.tab.set(0,null); return [b.tab.get(0)===b.seven,a.tab.get(0)]; });
t('var a=E(); var t=a.tab; a=null; return [t.length,t.get(0)(),t.get(1)(2)];',function(){ var a=E(); var t=a.tab; a=null; return [t.length,t.get(0)(),t.get(1)(2)]; });
t('var t=E().tab; var f=t.get(0); return [f(),f===t.get(0)];',function(){ var t=E().tab; var f=t.get(0); return [f(),f===t.get(0)]; });
t('var f=E().tab.get(2); return [f(),f.name];',function(){ var f=E().tab.get(2); return [f(),f.name]; });
t('var e=E(); var f=e.tab.get(2); e.tab.set(2,null); return [f(),e.tab.get(2),e.isnull(2)];',function(){ var e=E(); var f=e.tab.get(2); e.tab.set(2,null); return [f(),e.tab.get(2),e.isnull(2)]; });
t('var e=E(); var t=e.tab; var g=e.tab.get(1); e=null; return [g(5),t.get(1)===g];',function(){ var e=E(); var t=e.tab; var g=e.tab.get(1); e=null; return [g(5),t.get(1)===g]; });
t('return FT(2).length;',function(){ return FT(2).length; });
t('return FT(2).get(0);',function(){ return FT(2).get(0); });
t('return FT(2).get(1);',function(){ return FT(2).get(1); });
t('var t=FT(2); return [t.get(0),t.get(1)];',function(){ var t=FT(2); return [t.get(0),t.get(1)]; });
t('return FT(2,null).get(0);',function(){ return FT(2,null).get(0); });
t('var e=E(); var t=FT(2,e.seven); return [t.get(0)===e.seven,t.get(1)===e.seven,t.get(0)()];',function(){ var e=E(); var t=FT(2,e.seven); return [t.get(0)===e.seven,t.get(1)===e.seven,t.get(0)()]; });
t('var e=E(); var t=FT(2); t.set(0,e.seven); return [t.get(0)===e.seven,t.get(1),t.get(0)()];',function(){ var e=E(); var t=FT(2); t.set(0,e.seven); return [t.get(0)===e.seven,t.get(1),t.get(0)()]; });
t('var e=E(); var t=FT(2); t.set(1,e.tab.get(2)); return [t.get(1)===e.tab.get(2),t.get(1)()];',function(){ var e=E(); var t=FT(2); t.set(1,e.tab.get(2)); return [t.get(1)===e.tab.get(2),t.get(1)()]; });
t('var e=E(); var t=FT(1); t.grow(2,e.inc); return [t.get(0),t.get(1)===e.inc,t.get(2)(4),t.length];',function(){ var e=E(); var t=FT(1); t.grow(2,e.inc); return [t.get(0),t.get(1)===e.inc,t.get(2)(4),t.length]; });
t('var e=E(); var t=FT(1); return [t.grow(1,e.inc),t.grow(1),t.length,t.get(1)===e.inc,t.get(2)];',function(){ var e=E(); var t=FT(1); return [t.grow(1,e.inc),t.grow(1),t.length,t.get(1)===e.inc,t.get(2)]; });
t('var e=E(); var t=FT(2); t.set(0,e.seven); t.set(0,null); return t.get(0);',function(){ var e=E(); var t=FT(2); t.set(0,e.seven); t.set(0,null); return t.get(0); });
t('var e=E(); var t=FT(2,e.seven); t.set(1); return [t.get(0)===e.seven,t.get(1)];',function(){ var e=E(); var t=FT(2,e.seven); t.set(1); return [t.get(0)===e.seven,t.get(1)]; });
t('var e=E(); var t=FT(2,e.seven); t.set(0,e.inc); return [t.get(0)===e.inc,t.get(0)(1)];',function(){ var e=E(); var t=FT(2,e.seven); t.set(0,e.inc); return [t.get(0)===e.inc,t.get(0)(1)]; });
t('var e=E(); var t=FT(2); t.set(0,e.seven); t.set(1,t.get(0)); return t.get(0)===t.get(1);',function(){ var e=E(); var t=FT(2); t.set(0,e.seven); t.set(1,t.get(0)); return t.get(0)===t.get(1); });
t('var a=E(),b=E(); var t=FT(2); t.set(0,a.seven); t.set(1,b.seven); return [t.get(0)===a.seven,t.get(1)===b.seven,t.get(0)===t.get(1),t.get(0)(),t.get(1)()];',function(){ var a=E(),b=E(); var t=FT(2); t.set(0,a.seven); t.set(1,b.seven); return [t.get(0)===a.seven,t.get(1)===b.seven,t.get(0)===t.get(1),t.get(0)(),t.get(1)()]; });
t('var a=E(),b=E(); var t=FT(1); t.set(0,a.tab.get(2)); return [t.get(0)===a.tab.get(2),t.get(0)===b.tab.get(2)];',function(){ var a=E(),b=E(); var t=FT(1); t.set(0,a.tab.get(2)); return [t.get(0)===a.tab.get(2),t.get(0)===b.tab.get(2)]; });
t('var t=new WebAssembly.Table({element:"anyfunc",initial:1}); var e=E(); t.set(0,e.seven); return t.get(0)===e.seven;',function(){ var t=new WebAssembly.Table({element:"anyfunc",initial:1}); var e=E(); t.set(0,e.seven); return t.get(0)===e.seven; });
t('var t=FT(1); t.set(0,function(){});',function(){ var t=FT(1); t.set(0,function(){}); });
t('var t=FT(1); t.set(0,1);',function(){ var t=FT(1); t.set(0,1); });
t('var t=FT(1); t.set(0,undefined);',function(){ var t=FT(1); t.set(0,undefined); });
t('var t=FT(1); t.set(0,{});',function(){ var t=FT(1); t.set(0,{}); });
t('var t=FT(1); t.set(1,null);',function(){ var t=FT(1); t.set(1,null); });
t('var t=FT(1); t.get(1);',function(){ var t=FT(1); t.get(1); });
t('var t=FT(1); t.grow(1,{});',function(){ var t=FT(1); t.grow(1,{}); });
t('var t=FT(1); t.grow(1,undefined);',function(){ var t=FT(1); t.grow(1,undefined); });
t('var t=FT(1); return t.grow(0);',function(){ var t=FT(1); return t.grow(0); });
t('return new WebAssembly.Table({element:"funcref",initial:1},{});',function(){ return new WebAssembly.Table({element:"funcref",initial:1},{}); });
t('return new WebAssembly.Table({element:"funcref",initial:1},1);',function(){ return new WebAssembly.Table({element:"funcref",initial:1},1); });
t('return new WebAssembly.Table({element:"funcref",initial:1},undefined).length;',function(){ return new WebAssembly.Table({element:"funcref",initial:1},undefined).length; });
t('return new WebAssembly.Table({element:"funcref",initial:1},function(){});',function(){ return new WebAssembly.Table({element:"funcref",initial:1},function(){}); });
t('return new WebAssembly.Table({element:"funcref",initial:1,maximum:1}).grow(1);',function(){ return new WebAssembly.Table({element:"funcref",initial:1,maximum:1}).grow(1); });
t('var e=E(); var t=new WebAssembly.Table({element:"funcref",initial:1,maximum:2},e.seven); t.grow(1,e.inc); return [t.get(0)===e.seven,t.get(1)===e.inc,t.length];',function(){ var e=E(); var t=new WebAssembly.Table({element:"funcref",initial:1,maximum:2},e.seven); t.grow(1,e.inc); return [t.get(0)===e.seven,t.get(1)===e.inc,t.length]; });
t('var e=E(); var t=new WebAssembly.Table({element:"funcref",initial:1,maximum:2},e.seven); t.grow(2,e.inc);',function(){ var e=E(); var t=new WebAssembly.Table({element:"funcref",initial:1,maximum:2},e.seven); t.grow(2,e.inc); });
t('var e=E(); var t=FT(1); t.set(0,e.seven); return t.get(0)===E().seven;',function(){ var e=E(); var t=FT(1); t.set(0,e.seven); return t.get(0)===E().seven; });
t('return [E().seven===E().seven, E().seven===E().inc];',function(){ return [E().seven===E().seven, E().seven===E().inc]; });
t('var e=E(); var t=FT(3); for (var i=0;i<3;i++) t.set(i,e.tab.get(i)); return [t.get(0)===e.seven,t.get(1)===e.inc,t.get(2)===e.tab.get(2)];',function(){ var e=E(); var t=FT(3); for (var i=0;i<3;i++) t.set(i,e.tab.get(i)); return [t.get(0)===e.seven,t.get(1)===e.inc,t.get(2)===e.tab.get(2)]; });
t('var e=E(); var t=FT(2); t.set(0,e.seven); var g=t.get(0); t.set(0,null); return [g(),t.get(0)];',function(){ var e=E(); var t=FT(2); t.set(0,e.seven); var g=t.get(0); t.set(0,null); return [g(),t.get(0)]; });
t('var e=E(); return typeof e.tab.get(0);',function(){ var e=E(); return typeof e.tab.get(0); });
t('var e=E(); return String(e.tab.get(0)).slice(0,8);',function(){ var e=E(); return String(e.tab.get(0)).slice(0,8); });
t('var e=E(); return e.seven;',function(){ var e=E(); return e.seven; });
t('var e=E(); return JSON.stringify(e.seven);',function(){ var e=E(); return JSON.stringify(e.seven); });
t('var e=E(); return JSON.stringify(e.tab.get(2));',function(){ var e=E(); return JSON.stringify(e.tab.get(2)); });
t('var e=E(); return JSON.stringify({a:e.seven,b:e.tab.get(2),c:1});',function(){ var e=E(); return JSON.stringify({a:e.seven,b:e.tab.get(2),c:1}); });
t('var e=E(); return JSON.stringify([e.inc,e.tab.get(2),null]);',function(){ var e=E(); return JSON.stringify([e.inc,e.tab.get(2),null]); });
t('var e=E(); return JSON.stringify({a:[e.tab.get(1)],b:{c:e.seven}},null,2);',function(){ var e=E(); return JSON.stringify({a:[e.tab.get(1)],b:{c:e.seven}},null,2); });
t('var e=E(); return JSON.stringify(e.tab.get(0),null,2);',function(){ var e=E(); return JSON.stringify(e.tab.get(0),null,2); });
t('var e=E(); return JSON.stringify({f:e.tab.get(0),g:1},["f","g"]);',function(){ var e=E(); return JSON.stringify({f:e.tab.get(0),g:1},["f","g"]); });
t('var e=E(); return JSON.stringify(e);',function(){ var e=E(); return JSON.stringify(e); });
t('var e=E(); return JSON.stringify(e.tab);',function(){ var e=E(); return JSON.stringify(e.tab); });
t('return JSON.stringify(FT(1));',function(){ return JSON.stringify(FT(1)); });
t('var e=E(); var t=FT(1,e.seven); return JSON.stringify([t.get(0),{x:t.get(0)}]);',function(){ var e=E(); var t=FT(1,e.seven); return JSON.stringify([t.get(0),{x:t.get(0)}]); });
t('var e=E(); return typeof JSON.stringify(e.seven);',function(){ var e=E(); return typeof JSON.stringify(e.seven); });
