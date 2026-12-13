// Programs for the differential tests of exported WebAssembly functions as JavaScript Function
// objects. Every following line is independent and prints what the pinned native shell prints.
// tests/wasm_function_vm.rs compares this engine with the recorded output, corpus.golden, and
// (ignored) with the live native shell. The modules are those of the funcref corpus: F exports
// functions seven, inc, callind, size, tgrow, setinc, clear, isnull and setseven and a table tab of
// four functions whose third is no export; FM has a table with a maximum.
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
function churn(){for(var i=0;i<20;i++)new WebAssembly.Table({element:'externref',initial:1000000})}
t('return E().seven instanceof Function;',function(){ return E().seven instanceof Function; });
t('return Function.prototype.isPrototypeOf(E().seven);',function(){ return Function.prototype.isPrototypeOf(E().seven); });
t('return Object.prototype.isPrototypeOf(E().seven);',function(){ return Object.prototype.isPrototypeOf(E().seven); });
t('return E().seven.constructor===Function;',function(){ return E().seven.constructor===Function; });
t('return typeof E().seven;',function(){ return typeof E().seven; });
t('return Object.getOwnPropertyNames(E().seven);',function(){ return Object.getOwnPropertyNames(E().seven); });
t('return Object.getOwnPropertyNames(E().inc);',function(){ return Object.getOwnPropertyNames(E().inc); });
t('return Reflect.ownKeys(E().inc);',function(){ return Reflect.ownKeys(E().inc); });
t('return Object.keys(E().inc);',function(){ return Object.keys(E().inc); });
t('var f=E().inc; return [Object.getOwnPropertyDescriptor(f,"name"),Object.getOwnPropertyDescriptor(f,"length")];',function(){ var f=E().inc; return [Object.getOwnPropertyDescriptor(f,"name"),Object.getOwnPropertyDescriptor(f,"length")]; });
t('var f=E().seven; return [Object.getOwnPropertyDescriptor(f,"name"),Object.getOwnPropertyDescriptor(f,"length")];',function(){ var f=E().seven; return [Object.getOwnPropertyDescriptor(f,"name"),Object.getOwnPropertyDescriptor(f,"length")]; });
t('var f=E().tab.get(2); return [f.name,f.length,Object.getOwnPropertyDescriptor(f,"name").value];',function(){ var f=E().tab.get(2); return [f.name,f.length,Object.getOwnPropertyDescriptor(f,"name").value]; });
t('return E().seven.hasOwnProperty("name");',function(){ return E().seven.hasOwnProperty("name"); });
t('return E().seven.hasOwnProperty("length");',function(){ return E().seven.hasOwnProperty("length"); });
t('return E().seven.hasOwnProperty("prototype");',function(){ return E().seven.hasOwnProperty("prototype"); });
t('return E().seven.prototype;',function(){ return E().seven.prototype; });
t('return "prototype" in E().seven;',function(){ return "prototype" in E().seven; });
t('return E().seven.hasOwnProperty("call");',function(){ return E().seven.hasOwnProperty("call"); });
t('return E().seven.call===Function.prototype.call;',function(){ return E().seven.call===Function.prototype.call; });
t('return String(E().seven);',function(){ return String(E().seven); });
t('return new (E().seven)();',function(){ return new (E().seven)(); });
t('return new (E().inc)(1);',function(){ return new (E().inc)(1); });
t('return Reflect.construct(E().seven,[]);',function(){ return Reflect.construct(E().seven,[]); });
t('return Reflect.construct(function(){},[],E().seven);',function(){ return Reflect.construct(function(){},[],E().seven); });
t('var f=E().seven; f.name="x"; return f.name;',function(){ var f=E().seven; f.name="x"; return f.name; });
t('var f=E().seven; "use strict"; f.length=5; return f.length;',function(){ var f=E().seven; "use strict"; f.length=5; return f.length; });
t('var f=E().seven; return delete f.name;',function(){ var f=E().seven; return delete f.name; });
t('var f=E().seven; delete f.name; return [f.name,f.hasOwnProperty("name")];',function(){ var f=E().seven; delete f.name; return [f.name,f.hasOwnProperty("name")]; });
t('var f=E().seven; delete f.length; return [f.length,f.hasOwnProperty("length")];',function(){ var f=E().seven; delete f.length; return [f.length,f.hasOwnProperty("length")]; });
t('var f=E().seven; Object.defineProperty(f,"name",{value:"z"}); return f.name;',function(){ var f=E().seven; Object.defineProperty(f,"name",{value:"z"}); return f.name; });
t('var f=E().seven; Object.defineProperty(f,"length",{value:9}); return f.length;',function(){ var f=E().seven; Object.defineProperty(f,"length",{value:9}); return f.length; });
t('var f=E().seven; Object.defineProperty(f,"name",{value:"0"}); return f.name;',function(){ var f=E().seven; Object.defineProperty(f,"name",{value:"0"}); return f.name; });
t('var f=E().seven; Object.defineProperty(f,"name",{writable:true}); return Object.getOwnPropertyDescriptor(f,"name");',function(){ var f=E().seven; Object.defineProperty(f,"name",{writable:true}); return Object.getOwnPropertyDescriptor(f,"name"); });
t('var f=E().seven; Object.defineProperty(f,"extra",{value:1}); return [f.extra,Object.getOwnPropertyNames(f)];',function(){ var f=E().seven; Object.defineProperty(f,"extra",{value:1}); return [f.extra,Object.getOwnPropertyNames(f)]; });
t('var f=E().seven; f.extra=1; return [f.extra,Object.keys(f)];',function(){ var f=E().seven; f.extra=1; return [f.extra,Object.keys(f)]; });
t('var f=E().seven; return [Object.isExtensible(f),Object.isFrozen(f),Object.isSealed(f)];',function(){ var f=E().seven; return [Object.isExtensible(f),Object.isFrozen(f),Object.isSealed(f)]; });
t('var f=E().seven; Object.freeze(f); return [Object.isFrozen(f),Object.isExtensible(f),Object.getOwnPropertyDescriptor(f,"name").configurable];',function(){ var f=E().seven; Object.freeze(f); return [Object.isFrozen(f),Object.isExtensible(f),Object.getOwnPropertyDescriptor(f,"name").configurable]; });
t('var f=E().seven; Object.preventExtensions(f); f.x=1; return [f.x,Object.isExtensible(f)];',function(){ var f=E().seven; Object.preventExtensions(f); f.x=1; return [f.x,Object.isExtensible(f)]; });
t('var f=E().seven; f.__proto__=Object.prototype; return f instanceof Function;',function(){ var f=E().seven; f.__proto__=Object.prototype; return f instanceof Function; });
t('var f=E().seven; return f.__proto__===Function.prototype;',function(){ var f=E().seven; return f.__proto__===Function.prototype; });
t('var f=E().seven; return [f.name,f.length,E().inc.name,E().inc.length,E().tab.get(2).name];',function(){ var f=E().seven; return [f.name,f.length,E().inc.name,E().inc.length,E().tab.get(2).name]; });
t('var e=E(); return [e.seven.name,e.tab.get(2).name,e.callind.name,e.size.name,e.tgrow.length,e.setinc.length];',function(){ var e=E(); return [e.seven.name,e.tab.get(2).name,e.callind.name,e.size.name,e.tgrow.length,e.setinc.length]; });
t('var e=E(); var o={}; o[e.seven]=1; return Object.keys(o);',function(){ var e=E(); var o={}; o[e.seven]=1; return Object.keys(o); });
t('var f=E().seven; return f==f&&f===f&&f!=E().seven;',function(){ var f=E().seven; return f==f&&f===f&&f!=E().seven; });
t('var f=E().seven; return Object.getOwnPropertySymbols(f).length;',function(){ var f=E().seven; return Object.getOwnPropertySymbols(f).length; });
t('var f=E().seven; return Object.entries(f);',function(){ var f=E().seven; return Object.entries(f); });
t('var f=E().seven; var n=0; for (var k in f) n++; return n;',function(){ var f=E().seven; var n=0; for (var k in f) n++; return n; });
t('var f=E().seven; return JSON.stringify(Object.getOwnPropertyDescriptors(f));',function(){ var f=E().seven; return JSON.stringify(Object.getOwnPropertyDescriptors(f)); });
t('var f=E().seven; return f.call();',function(){ var f=E().seven; return f.call(); });
t('var f=E().seven; return f.apply(null,[]);',function(){ var f=E().seven; return f.apply(null,[]); });
t('return Function.prototype.isPrototypeOf(E().tab.get(1));',function(){ return Function.prototype.isPrototypeOf(E().tab.get(1)); });
t('var f=FT(1,E().seven).get(0); return [f instanceof Function,f.name];',function(){ var f=FT(1,E().seven).get(0); return [f instanceof Function,f.name]; });
t('var e=E(); return Object(e.seven)===e.seven;',function(){ var e=E(); return Object(e.seven)===e.seven; });
t('var e=E(); return e.seven+"" ;',function(){ var e=E(); return e.seven+"" ; });
t('var e=E(); return [e.seven].toString();',function(){ var e=E(); return [e.seven].toString(); });
t('var e=E(); return Array.isArray(e.seven);',function(){ var e=E(); return Array.isArray(e.seven); });
t('var e=E(); return Object.getOwnPropertyNames(e);',function(){ var e=E(); return Object.getOwnPropertyNames(e); });
t('var e=E(); return Object.getPrototypeOf(e);',function(){ var e=E(); return Object.getPrototypeOf(e); });
t('var f=E().seven; return [f instanceof (function(){}), typeof f];',function(){ var f=E().seven; return [f instanceof (function(){}), typeof f]; });
t('var f=E().seven; return ({}) instanceof f;',function(){ var f=E().seven; return ({}) instanceof f; });
t('var f=E().seven; return f.name+f.length;',function(){ var f=E().seven; return f.name+f.length; });
t('var f=E().tab.get(2); churn(); return [f.name,f.length,f instanceof Function,f()];',function(){ var f=E().tab.get(2); churn(); return [f.name,f.length,f instanceof Function,f()]; });
t('var e=E(); var f=e.tab.get(2), g=e.seven; e=null; churn(); var e2=E(); return [f===f,f.name,g.name,f(),g()];',function(){ var e=E(); var f=e.tab.get(2), g=e.seven; e=null; churn(); var e2=E(); return [f===f,f.name,g.name,f(),g()]; });
t('var t=E().tab; var f=t.get(2); churn(); return [t.get(2)===f,f.__proto__===Function.prototype,Object.getOwnPropertyNames(f)];',function(){ var t=E().tab; var f=t.get(2); churn(); return [t.get(2)===f,f.__proto__===Function.prototype,Object.getOwnPropertyNames(f)]; });
t('var t=E().tab; var s=[]; for(var i=0;i<3;i++) s.push(t.get(i)); churn(); return s.map(function(f,i){return [f===t.get(i),f.name,f.length,f instanceof Function]});',function(){ var t=E().tab; var s=[]; for(var i=0;i<3;i++) s.push(t.get(i)); churn(); return s.map(function(f,i){return [f===t.get(i),f.name,f.length,f instanceof Function]}); });
t('var f=E().seven; Object.defineProperty(f,"extra",{value:1}); churn(); return [f.extra,f.name,Object.getOwnPropertyNames(f)];',function(){ var f=E().seven; Object.defineProperty(f,"extra",{value:1}); churn(); return [f.extra,f.name,Object.getOwnPropertyNames(f)]; });
t('var f=E().inc; churn(); return [Object.getOwnPropertyDescriptor(f,"name").value,Object.getOwnPropertyDescriptor(f,"length").value];',function(){ var f=E().inc; churn(); return [Object.getOwnPropertyDescriptor(f,"name").value,Object.getOwnPropertyDescriptor(f,"length").value]; });
t('var t=FT(2); var f=E().inc; t.set(0,f); var g=t.get(0); f=null; churn(); return [g.name,g.length,g instanceof Function,t.get(0)===g,g(4)];',function(){ var t=FT(2); var f=E().inc; t.set(0,f); var g=t.get(0); f=null; churn(); return [g.name,g.length,g instanceof Function,t.get(0)===g,g(4)]; });
t('var e=E(); var f=e.tab.get(2); e.tab.set(2,null); churn(); return [f.name,f(),f instanceof Function];',function(){ var e=E(); var f=e.tab.get(2); e.tab.set(2,null); churn(); return [f.name,f(),f instanceof Function]; });
t('var f=E().seven; var o={f:f}; return [o.f===f,o.f.name,typeof o.f,o.f instanceof Function];',function(){ var f=E().seven; var o={f:f}; return [o.f===f,o.f.name,typeof o.f,o.f instanceof Function]; });
t('var f=E().seven; return Object.getOwnPropertyDescriptor(f,"prototype");',function(){ var f=E().seven; return Object.getOwnPropertyDescriptor(f,"prototype"); });
t('var f=E().seven; return [f.hasOwnProperty("name"),f.hasOwnProperty("length"),f.propertyIsEnumerable("name")];',function(){ var f=E().seven; return [f.hasOwnProperty("name"),f.hasOwnProperty("length"),f.propertyIsEnumerable("name")]; });
t('var a=E(),b=E(); return [a.seven.name===b.seven.name,a.seven===b.seven,a.seven.length===b.seven.length];',function(){ var a=E(),b=E(); return [a.seven.name===b.seven.name,a.seven===b.seven,a.seven.length===b.seven.length]; });
t('var f=E().seven; f.prototype=1; return [f.prototype,f.hasOwnProperty("prototype")];',function(){ var f=E().seven; f.prototype=1; return [f.prototype,f.hasOwnProperty("prototype")]; });
t('var f=E().seven; var g=Object.create(f); return [Object.getOwnPropertyNames(g),g.name,g.length,g instanceof Function];',function(){ var f=E().seven; var g=Object.create(f); return [Object.getOwnPropertyNames(g),g.name,g.length,g instanceof Function]; });
