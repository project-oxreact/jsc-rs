// Programs for the WebAssembly.Table differential tests. Every following line is independent and
// prints what the pinned native shell prints. tests/wasm_table_vm.rs compares this engine with the
// recorded output, corpus.golden, and (ignored) with the live native shell.
// OWN: an externref table of 2 (no maximum) exported under two names, and functions over it
// (size, grow, isnull, clear); IMPT: the same over an imported one, which it exports again;
// IMPMAX: imports a table of at least 1 with a maximum of 3; IMPF: imports a funcref table; OWNF:
// exports its own funcref table;
// IMP2: imports an externref table and has an own one of 2 to 6, exported, with functions that
// move entries between them (swap, dup, toown, fromown, fillfrom, growown, isnull).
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
var SIZE=[0xfc,0x10,0], SIZE1=[0xfc,0x10,1];
var GROW=[0xd0,EXT,0x20,0,0xfc,0x0f,0];
var ISNULL=[0x20,0,0x25,0,0xd1];
var CLEAR=[0x20,0,0xd0,EXT,0x26,0];
var TY=typesec([[[],[I32]],[[I32],[I32]],[[I32],[]],[[I32,I32],[]]]);
var OWN=mod(TY,funcs([0,1,1,2]),tabs([[EXT,2]]),exports([exp('t',1,0),exp('t2',1,0),exp('size',0,0),exp('grow',0,1),exp('isnull',0,2),exp('clear',0,3)]),code([body(SIZE),body(GROW),body(ISNULL),body(CLEAR)]));
var IMPT=mod(TY,sec(2,vec([impTable('env','t',EXT,2)])),funcs([0,1,1,2]),exports([exp('t',1,0),exp('size',0,0),exp('grow',0,1),exp('isnull',0,2),exp('clear',0,3)]),code([body(SIZE),body(GROW),body(ISNULL),body(CLEAR)]));
var IMPMAX=mod(sec(2,vec([impTable('env','t',EXT,1,3)])));
var IMPF=mod(sec(2,vec([impTable('env','t',FUN,1)])));
var OWNF=mod(tabs([[FUN,2]]),exports([exp('f',1,0)]));
var SWAP=[0x20,0,0x25,0,0x21,2, 0x20,0,0x20,1,0x25,0,0x26,0, 0x20,1,0x20,2,0x26,0];
var DUP=[0x20,1,0x20,0,0x25,0,0x26,0];
var TOOWN=[0x20,1,0x20,0,0x25,0,0x26,1];
var FROMOWN=[0x20,1,0x20,0,0x25,1,0x26,0];
var FILLFROM=[0x20,0,0x41,0,0x25,0,0x20,1,0xfc,0x11,0];
var GROWOWN=[0xd0,EXT,0x20,0,0xfc,0x0f,1];
var IMP2=mod(TY,sec(2,vec([impTable('env','t',EXT,2)])),funcs([0,0,3,3,3,3,3,1,1]),tabs([[EXT,2,6]]),
  exports([exp('t',1,0),exp('own',1,1),exp('size',0,0),exp('ownsize',0,1),exp('swap',0,2),exp('dup',0,3),exp('toown',0,4),exp('fromown',0,5),exp('fillfrom',0,6),exp('growown',0,7),exp('isnull',0,8)]),
  code([body(SIZE),body(SIZE1),body(SWAP,[1,1,EXT]),body(DUP),body(TOOWN),body(FROMOWN),body(FILLFROM),body(GROWOWN),body(ISNULL)]));
function TB(n,i){return new WebAssembly.Table({element:'externref',initial:n},i)}
t('return new WebAssembly.Table({element:"externref", initial:2}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:2}).length; });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(0);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(0); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(0)===undefined;',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(0)===undefined; });
t('var t=new WebAssembly.Table({element:"externref", initial:2}, 7); return t.get(1);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}, 7); return t.get(1); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(3);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(3); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); t.grow(3); return t.get(4);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); t.grow(3); return t.get(4); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); t.grow(3,"x"); return t.get(4);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); t.grow(3,"x"); return t.get(4); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.set(0);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.set(0); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); t.set(0); return t.get(0);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); t.set(0); return t.get(0); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); t.set(0,null); return t.get(0);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); t.set(0,null); return t.get(0); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); t.set(0,null); return t.get(0)===null',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); t.set(0,null); return t.get(0)===null; });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(2);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(2); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.set(2,1);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.set(2,1); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(-1);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(-1); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(1.5);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(1.5); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get("1");',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get("1"); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get();',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(NaN);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(NaN); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(Infinity);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(Infinity); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(4294967296);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.get(4294967296); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(-1);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(-1); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow();',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(); });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(0);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(0); });
t('var t=new WebAssembly.Table({element:"externref", initial:2, maximum:3}); return t.grow(2);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2, maximum:3}); return t.grow(2); });
t('var t=new WebAssembly.Table({element:"externref", initial:2, maximum:3}); t.grow(1); return t.length',function(){ var t=new WebAssembly.Table({element:"externref", initial:2, maximum:3}); t.grow(1); return t.length; });
t('var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(10000000);',function(){ var t=new WebAssembly.Table({element:"externref", initial:2}); return t.grow(10000000); });
t('return new WebAssembly.Table({element:"externref", initial:10000001});',function(){ return new WebAssembly.Table({element:"externref", initial:10000001}); });
t('return new WebAssembly.Table({element:"externref", initial:3, maximum:2});',function(){ return new WebAssembly.Table({element:"externref", initial:3, maximum:2}); });
t('return new WebAssembly.Table({element:"externref", minimum:3, initial:2});',function(){ return new WebAssembly.Table({element:"externref", minimum:3, initial:2}); });
t('return new WebAssembly.Table({element:"externref", minimum:3}).length;',function(){ return new WebAssembly.Table({element:"externref", minimum:3}).length; });
t('return new WebAssembly.Table({element:"externref"});',function(){ return new WebAssembly.Table({element:"externref"}); });
t('return new WebAssembly.Table({element:"externref", initial:-1});',function(){ return new WebAssembly.Table({element:"externref", initial:-1}); });
t('return new WebAssembly.Table({element:"externref", initial:"3"}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:"3"}).length; });
t('return new WebAssembly.Table({element:"externref", initial:1.9}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:1.9}).length; });
t('return new WebAssembly.Table({element:"externref", initial:NaN}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:NaN}).length; });
t('return new WebAssembly.Table({element:"externref", initial:0, maximum:-1});',function(){ return new WebAssembly.Table({element:"externref", initial:0, maximum:-1}); });
t('return new WebAssembly.Table({element:"externref", initial:0, maximum:undefined}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:0, maximum:undefined}).length; });
t('return new WebAssembly.Table({element:"externref", initial:0, maximum:null}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:0, maximum:null}).length; });
t('return new WebAssembly.Table({element:"externref", initial:0, maximum:4294967296});',function(){ return new WebAssembly.Table({element:"externref", initial:0, maximum:4294967296}); });
t('return new WebAssembly.Table({element:"externref", initial:0, maximum:4294967295}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:0, maximum:4294967295}).length; });
t('return new WebAssembly.Table({element:"funcref", initial:2}).length;',function(){ return new WebAssembly.Table({element:"funcref", initial:2}).length; });
t('return new WebAssembly.Table({element:"anyfunc", initial:2}).length;',function(){ return new WebAssembly.Table({element:"anyfunc", initial:2}).length; });
t('return new WebAssembly.Table({element:"anyfunc", initial:2}).get(0);',function(){ return new WebAssembly.Table({element:"anyfunc", initial:2}).get(0); });
t('return new WebAssembly.Table({element:"anyfunc", initial:2}).get(0)===null;',function(){ return new WebAssembly.Table({element:"anyfunc", initial:2}).get(0)===null; });
t('return new WebAssembly.Table({element:"funcref", initial:2}, 5);',function(){ return new WebAssembly.Table({element:"funcref", initial:2}, 5); });
t('var t=new WebAssembly.Table({element:"funcref", initial:2}); t.set(0, 5);',function(){ var t=new WebAssembly.Table({element:"funcref", initial:2}); t.set(0, 5); });
t('var t=new WebAssembly.Table({element:"funcref", initial:2}); t.set(0, null); return t.get(0);',function(){ var t=new WebAssembly.Table({element:"funcref", initial:2}); t.set(0, null); return t.get(0); });
t('var t=new WebAssembly.Table({element:"funcref", initial:2}); return t.grow(1, 5);',function(){ var t=new WebAssembly.Table({element:"funcref", initial:2}); return t.grow(1, 5); });
t('return new WebAssembly.Table({element:"i32", initial:2});',function(){ return new WebAssembly.Table({element:"i32", initial:2}); });
t('return new WebAssembly.Table({initial:2});',function(){ return new WebAssembly.Table({initial:2}); });
t('return new WebAssembly.Table();',function(){ return new WebAssembly.Table(); });
t('return new WebAssembly.Table(1);',function(){ return new WebAssembly.Table(1); });
t('return new WebAssembly.Table("x");',function(){ return new WebAssembly.Table("x"); });
t('return new WebAssembly.Table(null);',function(){ return new WebAssembly.Table(null); });
t('return WebAssembly.Table({element:"externref", initial:1});',function(){ return WebAssembly.Table({element:"externref", initial:1}); });
t('return new WebAssembly.Table({element:"externref", initial:1, address:"i32"}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:1, address:"i32"}).length; });
t('return new WebAssembly.Table({element:"externref", initial:1, address:"i64"}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:1, address:"i64"}).length; });
t('return new WebAssembly.Table({element:"externref", initial:1, address:"x"}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:1, address:"x"}).length; });
t('return new WebAssembly.Table({element:"externref", initial:1, address:undefined}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:1, address:undefined}).length; });
t('return new WebAssembly.Table({element:"externref", initial:1, address:null}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:1, address:null}).length; });
t('return new WebAssembly.Table({element:"externref", initial:1, address:5}).length;',function(){ return new WebAssembly.Table({element:"externref", initial:1, address:5}).length; });
t('return new WebAssembly.Table({element:"externref", initial:1}, undefined).get(0);',function(){ return new WebAssembly.Table({element:"externref", initial:1}, undefined).get(0); });
t('return new WebAssembly.Table({element:"externref", initial:1}, null).get(0);',function(){ return new WebAssembly.Table({element:"externref", initial:1}, null).get(0); });
t('return new WebAssembly.Table({element:"externref", initial:1}, null).get(0)===null;',function(){ return new WebAssembly.Table({element:"externref", initial:1}, null).get(0)===null; });
t('return new WebAssembly.Table({element:"externref", initial:1}, undefined).get(0)===undefined;',function(){ return new WebAssembly.Table({element:"externref", initial:1}, undefined).get(0)===undefined; });
t('var t=new WebAssembly.Table({element:"externref", initial:1}); return t.grow(1, undefined);',function(){ var t=new WebAssembly.Table({element:"externref", initial:1}); return t.grow(1, undefined); });
t('var t=new WebAssembly.Table({element:"externref", initial:1}); t.grow(1, undefined); return t.get(1)',function(){ var t=new WebAssembly.Table({element:"externref", initial:1}); t.grow(1, undefined); return t.get(1)===undefined; });
t('var t=new WebAssembly.Table({element:"externref", initial:1}); t.grow(1); return t.get(1)===undefine',function(){ var t=new WebAssembly.Table({element:"externref", initial:1}); t.grow(1); return t.get(1)===undefined; });
t('var t=new WebAssembly.Table({element:"externref", initial:1}); t.grow(1,null); return t.get(1)===nul',function(){ var t=new WebAssembly.Table({element:"externref", initial:1}); t.grow(1,null); return t.get(1)===null; });
t('own t.length',function(){return inst(OWN).exports.t.length});
t('own t.get0',function(){return inst(OWN).exports.t.get(0)});
t('own t.get0 null',function(){return inst(OWN).exports.t.get(0)===null});
t('own same obj',function(){var e=inst(OWN).exports;return e.t===e.t2});
t('own same obj2',function(){var i=inst(OWN);return i.exports.t===i.exports.t});
t('own two inst differ',function(){return inst(OWN).exports.t===inst(OWN).exports.t});
t('own size',function(){return inst(OWN).exports.size()});
t('own grow js sees',function(){var e=inst(OWN).exports;var r=e.grow(3);return [r,e.t.length,e.size()]});
t('own js grow wasm sees',function(){var e=inst(OWN).exports;var r=e.t.grow(2);return [r,e.t.length,e.size()]});
t('own js set wasm null?',function(){var e=inst(OWN).exports;e.t.set(0,{});return [e.isnull(0),e.isnull(1)]});
t('own wasm clear js sees',function(){var e=inst(OWN).exports;e.t.set(0,'s');e.clear(0);return [e.t.get(0),e.t.get(0)===null]});
t('own get oob',function(){return inst(OWN).exports.t.get(2)});
t('own isnull oob',function(){return inst(OWN).exports.isnull(2)});
t('own string',function(){return String(inst(OWN).exports.t)});
t('own typeof',function(){return typeof inst(OWN).exports.t});
t('own length assign',function(){var e=inst(OWN).exports;e.t.length=9;return e.t.length});
t('own length strict',function(){'use strict';var e=inst(OWN).exports;e.t.length=9;return e.t.length});
t('own keys',function(){return Object.keys(inst(OWN).exports)});
t('imp js table length',function(){var T=new WebAssembly.Table({element:'externref',initial:3});return inst(IMPT,{env:{t:T}}).exports.size()});
t('imp same obj',function(){var T=new WebAssembly.Table({element:'externref',initial:3});return inst(IMPT,{env:{t:T}}).exports.t===T});
t('imp isnull undefined init',function(){var T=new WebAssembly.Table({element:'externref',initial:3});return inst(IMPT,{env:{t:T}}).exports.isnull(0)});
t('imp isnull null init',function(){var T=new WebAssembly.Table({element:'externref',initial:3},null);return inst(IMPT,{env:{t:T}}).exports.isnull(0)});
t('imp wasm grow',function(){var T=new WebAssembly.Table({element:'externref',initial:3});var e=inst(IMPT,{env:{t:T}}).exports;var r=e.grow(2);return [r,T.length,T.get(4)]});
t('imp wasm grow fill is null',function(){var T=new WebAssembly.Table({element:'externref',initial:3});var e=inst(IMPT,{env:{t:T}}).exports;e.grow(2);return T.get(4)===null});
t('imp wasm grow max',function(){var T=new WebAssembly.Table({element:'externref',initial:3,maximum:4});var e=inst(IMPT,{env:{t:T}}).exports;return [e.grow(2),e.grow(1),T.length]});
t('imp clear',function(){var T=new WebAssembly.Table({element:'externref',initial:3},'a');var e=inst(IMPT,{env:{t:T}}).exports;e.clear(1);return [T.get(0),T.get(1),T.get(2)]});
t('imp shared two inst',function(){var T=new WebAssembly.Table({element:'externref',initial:3});var a=inst(IMPT,{env:{t:T}}).exports,b=inst(IMPT,{env:{t:T}}).exports;a.grow(4);return [b.size(),T.length]});
t('link not table',function(){return inst(IMPT,{env:{t:{}}})});
t('link number',function(){return inst(IMPT,{env:{t:1}})});
t('link undefined',function(){return inst(IMPT,{env:{}})});
t('link small',function(){return inst(IMPT,{env:{t:new WebAssembly.Table({element:'externref',initial:1})}})});
t('link funcref',function(){return inst(IMPT,{env:{t:new WebAssembly.Table({element:'funcref',initial:2})}})});
t('link no max',function(){return inst(IMPMAX,{env:{t:new WebAssembly.Table({element:'externref',initial:2})}})});
t('link bigger max',function(){return inst(IMPMAX,{env:{t:new WebAssembly.Table({element:'externref',initial:2,maximum:4})}})});
t('link ok max',function(){return inst(IMPMAX,{env:{t:new WebAssembly.Table({element:'externref',initial:2,maximum:3})}})!==null});
t('link ok max smaller',function(){return inst(IMPMAX,{env:{t:new WebAssembly.Table({element:'externref',initial:2,maximum:2})}})!==null});
t('link memory for table',function(){return inst(IMPT,{env:{t:new WebAssembly.Memory({initial:1})}})});
t('link global for table',function(){return inst(IMPT,{env:{t:new WebAssembly.Global({value:'i32'},1)}})});
t('link funcref wants funcref, given externref',function(){return inst(IMPF,{env:{t:new WebAssembly.Table({element:'externref',initial:2})}})});
t('import desc',function(){return WebAssembly.Module.imports(new WebAssembly.Module(IMPT))});
t('export desc',function(){return WebAssembly.Module.exports(new WebAssembly.Module(OWN))});
t('sym element',function(){return new WebAssembly.Table({element:Symbol('x'),initial:1})});
t('sym address',function(){return new WebAssembly.Table({address:Symbol('x'),element:'externref',initial:1})});
t('num element',function(){return new WebAssembly.Table({element:1,initial:1})});
t('undefined element',function(){return new WebAssembly.Table({element:undefined,initial:1})});
t('bool address',function(){return new WebAssembly.Table({address:true,element:'externref',initial:1})});
t('bigint initial',function(){return new WebAssembly.Table({element:'externref',initial:1n})});
t('sym initial',function(){return new WebAssembly.Table({element:'externref',initial:Symbol('s')})});
t('str initial',function(){return new WebAssembly.Table({element:'externref',initial:'0x2'}).length});
t('bool initial',function(){return new WebAssembly.Table({element:'externref',initial:true}).length});
t('null initial',function(){return new WebAssembly.Table({element:'externref',initial:null}).length});
t('neg zero',function(){return new WebAssembly.Table({element:'externref',initial:-0}).length});
t('neg frac',function(){return new WebAssembly.Table({element:'externref',initial:-0.5}).length});
t('get sym',function(){var t=new WebAssembly.Table({element:'externref',initial:1});return t.get(Symbol('q'))});
t('get bigint',function(){var t=new WebAssembly.Table({element:'externref',initial:1});return t.get(1n)});
t('get null',function(){var t=new WebAssembly.Table({element:'externref',initial:1});return t.get(null)});
t('get true',function(){var t=new WebAssembly.Table({element:'externref',initial:2});return t.get(true)});
t('get str',function(){var t=new WebAssembly.Table({element:'externref',initial:2});return t.get('0x1')});
t('get -0.9',function(){var t=new WebAssembly.Table({element:'externref',initial:2});return t.get(-0.9)});
t('set sym value',function(){var t=new WebAssembly.Table({element:'externref',initial:2});var s=Symbol('v');t.set(0,s);return t.get(0)===s});
t('set bigint value',function(){var t=new WebAssembly.Table({element:'externref',initial:2});t.set(0,5n);return typeof t.get(0)+t.get(0)});
t('set NaN',function(){var t=new WebAssembly.Table({element:'externref',initial:2});t.set(0,NaN);return Object.is(t.get(0),NaN)});
t('set -0',function(){var t=new WebAssembly.Table({element:'externref',initial:2});t.set(0,-0);return Object.is(t.get(0),-0)});
t('set str ident',function(){var t=new WebAssembly.Table({element:'externref',initial:2});var s='ab'+'cd';t.set(0,s);return t.get(0)===s});
t('set obj ident',function(){var t=new WebAssembly.Table({element:'externref',initial:2});var o={a:1};t.set(0,o);t.set(1,o);return [t.get(0)===o,t.get(1)===o,t.get(0).a]});
t('set fn',function(){var t=new WebAssembly.Table({element:'externref',initial:2});var f=function(){return 3};t.set(0,f);return t.get(0)===f&&t.get(0)()});
t('set arr',function(){var t=new WebAssembly.Table({element:'externref',initial:2});var a=[1,2];t.set(0,a);a.push(3);return t.get(0).length});
t('set table in itself',function(){var t=new WebAssembly.Table({element:'externref',initial:2});t.set(0,t);return t.get(0)===t});
t('funcref set fn',function(){var t=new WebAssembly.Table({element:'funcref',initial:2});t.set(0,function(){})});
t('funcref set obj',function(){var t=new WebAssembly.Table({element:'funcref',initial:2});t.set(0,{})});
t('funcref set undefined',function(){var t=new WebAssembly.Table({element:'funcref',initial:2});t.set(0,undefined)});
t('funcref set none',function(){var t=new WebAssembly.Table({element:'funcref',initial:2});t.set(0);return t.get(0)});
t('funcref grow none',function(){var t=new WebAssembly.Table({element:'funcref',initial:2});return [t.grow(1),t.get(2)]});
t('funcref grow undefined',function(){var t=new WebAssembly.Table({element:'funcref',initial:2});return t.grow(1,undefined)});
t('funcref ctor undefined',function(){return new WebAssembly.Table({element:'funcref',initial:2},undefined)});
t('funcref ctor oob',function(){var t=new WebAssembly.Table({element:'funcref',initial:2});return t.set(5,5)});
t('externref set oob first',function(){var t=new WebAssembly.Table({element:'externref',initial:2});return t.set(5)});
t('funcref max',function(){var t=new WebAssembly.Table({element:'funcref',initial:2,maximum:2});return t.grow(1)});
t('grow big max',function(){var t=new WebAssembly.Table({element:'externref',initial:0,maximum:4294967295});return t.grow(10000001)});
t('length desc',function(){return typeof Object.getOwnPropertyDescriptor(new WebAssembly.Table({element:'externref',initial:0}),'length')});
t('own keys',function(){return Object.getOwnPropertyNames(new WebAssembly.Table({element:'externref',initial:0}))});
t('in length',function(){return 'length' in new WebAssembly.Table({element:'externref',initial:0})});
t('in get',function(){return 'get' in new WebAssembly.Table({element:'externref',initial:0})});
t('in type',function(){return 'type' in new WebAssembly.Table({element:'externref',initial:0})});
t('type read',function(){return typeof new WebAssembly.Table({element:'externref',initial:0}).type});
t('table + 1',function(){return new WebAssembly.Table({element:'externref',initial:0})+1});
t('json',function(){return JSON.stringify(new WebAssembly.Table({element:'externref',initial:0}))});
t('delete length',function(){var t=new WebAssembly.Table({element:'externref',initial:0});return delete t.length});
t('own prop on table',function(){var t=new WebAssembly.Table({element:'externref',initial:0});t.x=5;return t.x});
t('shadow length',function(){var t=new WebAssembly.Table({element:'externref',initial:2});Object.defineProperty(t,'length',{value:9});return t.length});
t('shadow get',function(){var t=new WebAssembly.Table({element:'externref',initial:2});t.get=function(){return 'mine'};return t.get(0)});
t('desc array',function(){return new WebAssembly.Table([]).length});
t('desc function',function(){var f=function(){};f.element='externref';f.initial=2;return new WebAssembly.Table(f).length});
t('extra args',function(){return new WebAssembly.Table({element:'externref',initial:1},7,8).get(0)});
t('imp2 swap',function(){var a={n:1},b={n:2},T=TB(2);T.set(0,a);T.set(1,b);var e=inst(IMP2,{env:{t:T}}).exports;e.swap(0,1);return [T.get(0)===b,T.get(1)===a]});
t('imp2 swap same index',function(){var a={},T=TB(2);T.set(1,a);var e=inst(IMP2,{env:{t:T}}).exports;e.swap(1,1);return T.get(1)===a});
t('imp2 swap null and value',function(){var a={},T=TB(2,null);T.set(0,a);var e=inst(IMP2,{env:{t:T}}).exports;e.swap(0,1);return [T.get(0),T.get(1)===a]});
t('imp2 swap oob',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;e.swap(0,2)});
t('imp2 swap oob traps leaves table',function(){var a={},T=TB(2);T.set(0,a);var e=inst(IMP2,{env:{t:T}}).exports;try{e.swap(0,2)}catch(x){}return T.get(0)===a});
t('imp2 dup',function(){var a={},T=TB(3,null);T.set(0,a);var e=inst(IMP2,{env:{t:T}}).exports;e.dup(0,2);return [T.get(0)===a,T.get(1),T.get(2)===a]});
t('imp2 toown moves every kind of value',function(){var T=TB(8,null),s=Symbol('s'),f=function(){return 7},arr=[1],vals=[s,5n,'str'+'ing',f,arr,NaN,-0,undefined];vals.forEach(function(v,i){T.set(i,v)});var e=inst(IMP2,{env:{t:T}}).exports;e.growown(4);for(var i=0;i<6;i++)e.toown(i,i);var o=e.own;return [o.get(0)===s,o.get(1)===5n,o.get(2),o.get(3)===f,o.get(4)===arr,Object.is(o.get(5),NaN)]});
t('imp2 dup moves -0 and undefined',function(){var T=TB(3,null);T.set(0,-0);T.set(1,undefined);var e=inst(IMP2,{env:{t:T}}).exports;e.dup(0,2);e.dup(1,0);return [Object.is(T.get(2),-0),T.get(0)===undefined,e.isnull(0)]});
t('imp2 dup undefined is not null',function(){var T=TB(2);var e=inst(IMP2,{env:{t:T}}).exports;e.dup(0,1);return [T.get(1)===undefined,e.isnull(0),e.isnull(1)]});
t('imp2 isnull follows script writes',function(){var T=TB(3,null);var e=inst(IMP2,{env:{t:T}}).exports;var r=[e.isnull(0)];T.set(0,0);r.push(e.isnull(0));T.set(0,undefined);r.push(e.isnull(0));T.set(0,null);r.push(e.isnull(0));return r});
t('imp2 toown',function(){var a={},T=TB(2);T.set(0,a);var e=inst(IMP2,{env:{t:T}}).exports;e.toown(0,1);return [e.own.get(1)===a,e.own.get(0),e.own.length]});
t('imp2 own starts null',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;return [e.own.get(0),e.own.get(1),e.own.length]});
t('imp2 fromown',function(){var a={},T=TB(2,null),e=inst(IMP2,{env:{t:T}}).exports;e.own.set(0,a);e.fromown(0,1);return [T.get(0),T.get(1)===a]});
t('imp2 own set by script seen by wasm',function(){var e=inst(IMP2,{env:{t:TB(2,null)}}).exports;e.own.set(1,'x');e.toown(0,0);e.fromown(1,0);return e.isnull(0)});
t('imp2 fillfrom',function(){var a={},T=TB(4,null);T.set(0,a);var e=inst(IMP2,{env:{t:T}}).exports;e.fillfrom(1,3);return [1,2,3].map(function(i){return T.get(i)===a})});
t('imp2 fillfrom oob',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;e.fillfrom(1,2)});
t('imp2 fillfrom zero at end',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;return e.fillfrom(2,0)});
t('imp2 growown',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;return [e.growown(3),e.own.length,e.ownsize()]});
t('imp2 growown past maximum',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;return [e.growown(5),e.own.length]});
t('imp2 own grown by script',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;return [e.own.grow(2,'f'),e.ownsize(),e.own.get(3)]});
t('imp2 own grow past maximum',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;return e.own.grow(5)});
t('imp2 own exported once',function(){var e=inst(IMP2,{env:{t:TB(2)}}).exports;return e.own===e.own&&e.own!==e.t});
t('imp2 t is the import',function(){var T=TB(2);return inst(IMP2,{env:{t:T}}).exports.t===T});
t('imp2 two instances share',function(){var a={},T=TB(2),x=inst(IMP2,{env:{t:T}}).exports,y=inst(IMP2,{env:{t:T}}).exports;T.set(0,a);y.swap(0,1);return [x.isnull(0),x.isnull(1),T.get(1)===a,x.own!==y.own]});
t('imp2 own table imported by another instance',function(){var a={},x=inst(IMP2,{env:{t:TB(2)}}).exports;x.own.set(0,a);var y=inst(IMPT,{env:{t:x.own}}).exports;return [y.t===x.own,y.size(),y.isnull(0),y.grow(2),x.own.length,x.ownsize()]});
t('imp2 own table as its own import',function(){var x=inst(IMP2,{env:{t:TB(2)}}).exports;var y=inst(IMP2,{env:{t:x.own}}).exports;y.swap(0,1);x.own.set(0,'a');return [y.t===x.own,y.isnull(0),y.size()]});
t('imp2 own table maximum above the importers',function(){var x=inst(IMP2,{env:{t:TB(2)}}).exports;return inst(IMPMAX,{env:{t:x.own}})!==null});
t('imp2 own table grown to its maximum',function(){var x=inst(IMP2,{env:{t:TB(2)}}).exports;x.own.grow(4);return x.own.length});
t('imp2 grow imported by wasm then script',function(){var T=TB(2,'a'),e=inst(IMP2,{env:{t:T}}).exports;return [e.size(),T.grow(1),e.size(),T.get(2)]});
t('imp2 values survive collection',function(){var T=TB(50,null),e=inst(IMP2,{env:{t:T}}).exports;for(var i=0;i<50;i++)T.set(i,{i:i,s:'k'+i});for(var i=0;i<49;i++)e.dup(i,i+1);var junk;for(var r=0;r<60;r++){junk=[];for(var j=0;j<300;j++)junk.push({a:j,b:'x'+j+r})}var ok=0;for(var i=0;i<50;i++){var v=T.get(i);if(v.i===0&&v.s==='k0')ok++}return ok});
t('values survive collection',function(){var T=TB(100,null);for(var i=0;i<100;i++)T.set(i,{id:i,s:'k'+i,big:BigInt(i)*10n});var junk;for(var r=0;r<60;r++){junk=[];for(var j=0;j<300;j++)junk.push({a:j,b:'x'+j+r})}var ok=0;for(var i=0;i<100;i++){var o=T.get(i);if(o.id===i&&o.s==='k'+i&&o.big===BigInt(i)*10n)ok++}return ok});
t('table in a table',function(){var A=TB(1),B=TB(1);A.set(0,B);B.set(0,A);return [A.get(0)===B,B.get(0)===A,A.get(0).get(0)===A]});
t('values overwritten and read back',function(){var T=TB(2),o={};T.set(0,o);T.set(0,1);T.set(0,o);return T.get(0)===o});
t('a value in two tables',function(){var A=TB(1),B=TB(1),o={};A.set(0,o);B.set(0,A.get(0));return B.get(0)===o});
t('one table many indexes',function(){var T=TB(5),o={x:1};for(var i=0;i<5;i++)T.set(i,o);var r=0;for(var i=0;i<5;i++)if(T.get(i)===o)r++;return r});
t('grow keeps values',function(){var T=TB(2),o={};T.set(1,o);T.grow(10,o);return [T.get(1)===o,T.get(11)===o,T.length]});
t('grow with null',function(){var T=TB(1);T.grow(2,null);return [T.get(0)===undefined,T.get(1),T.get(2)]});
t('grow zero',function(){var T=TB(3);return [T.grow(0),T.length]});
t('grow by string',function(){var T=TB(1);return [T.grow('2'),T.length]});
t('grow failed leaves table',function(){var T=new WebAssembly.Table({element:'externref',initial:1,maximum:2},'a');try{T.grow(5,'b')}catch(e){}return [T.length,T.get(0)]});
t('set conversion order index then value',function(){var T=TB(1);try{T.set(Symbol('i'),5)}catch(e){return e.name+': '+e.message}});
t('get returns undefined for fresh slots',function(){var T=TB(3);return [T.get(0)===undefined,T.get(2)===undefined]});
t('table length after many grows',function(){var T=new WebAssembly.Table({element:'externref',initial:0,maximum:100});for(var i=0;i<10;i++)T.grow(i);return T.length});
t('length is not writable',function(){var T=TB(2);T.length=5;return T.length});
t('length write throws in strict code',function(){'use strict';var T=TB(2);T.length=5});
t('funcref table of nulls',function(){var T=new WebAssembly.Table({element:'funcref',initial:3});return [T.length,T.get(0),T.grow(2),T.length,T.get(4)]});
t('funcref table set null',function(){var T=new WebAssembly.Table({element:'anyfunc',initial:2});T.set(1,null);T.set(0);return [T.get(0),T.get(1)]});
t('funcref table bad value',function(){var T=new WebAssembly.Table({element:'funcref',initial:2});T.set(0,1)});
t('funcref table grow bad value',function(){var T=new WebAssembly.Table({element:'funcref',initial:2});T.grow(1,{})});
t('funcref table bad index first',function(){var T=new WebAssembly.Table({element:'funcref',initial:2});T.set(2,1)});
t('funcref table maximum',function(){var T=new WebAssembly.Table({element:'funcref',initial:1,maximum:2});return [T.grow(1),T.length,(function(){try{T.grow(1)}catch(e){return e.message}})()]});
t('imp null init table is null for wasm',function(){var T=TB(2,null);var e=inst(IMP2,{env:{t:T}}).exports;return [e.isnull(0),e.isnull(1)]});
t('own table exports both names the same',function(){var e=inst(OWN).exports;return [e.t===e.t2,e.t.length]});
t('own table not shared between instances',function(){var a=inst(OWN).exports,b=inst(OWN).exports;a.t.grow(2);return [a.t.length,b.t.length,a.t===b.t]});
t('own table wasm and script grow',function(){var e=inst(OWN).exports;e.grow(1);e.t.grow(1);return [e.t.length,e.size()]});
t('own table mutation visible both ways',function(){var e=inst(OWN).exports,o={};e.t.set(1,o);var r=[e.isnull(1),e.t.get(1)===o];e.clear(1);r.push(e.t.get(1));return r});
