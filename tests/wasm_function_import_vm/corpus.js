// Programs for the differential tests of WebAssembly functions imported from another instance.
// Every following line is independent and prints what the pinned native shell prints.
// tests/wasm_function_import_vm.rs compares this engine with the recorded output, corpus.golden,
// and (ignored) with the live native shell.
// P: a provider that exports add(i32,i32)->i32 (also as add2), seven, id64(i64)->i64,
// fadd(f64,f64)->f64, boom (unreachable), spin (an endless loop), neg(i32)->i32, div(i32,i32)->i32
// and a funcref table tab of 3 whose third entry, double(i32)->i32, no export names.
// CONS(params, results) is a consumer that imports env.f of that signature and exports it again as
// re and re2, calls it from call, and exports a funcref table tab holding the import and call.
// STARTI imports env.f ()->() as its start function.
function t(l,f){try{var r=f();print(l,'=>',r===undefined?'undefined':JSON.stringify(r));}catch(e){print(l,'!!',e.name+': '+e.message);}}
function churn(){for(var i=0;i<20;i++)new WebAssembly.Table({element:'externref',initial:1000000})}
function leb(n){var o=[];do{var b=n&127;n>>>=7;if(n)b|=128;o.push(b)}while(n);return o}
function utf8(s){var o=[];for(var i=0;i<s.length;i++){o.push(s.charCodeAt(i))}return o}
function nm(s){var b=utf8(s);return leb(b.length).concat(b)}
function sec(id,b){return [id].concat(leb(b.length),b)}
function vec(items){var o=leb(items.length);items.forEach(function(x){o=o.concat(x)});return o}
function mod(){var o=[0,97,115,109,1,0,0,0];for(var i=0;i<arguments.length;i++)o=o.concat(arguments[i]);return new Uint8Array(o)}
var I32=0x7f,I64=0x7e,F32=0x7d,F64=0x7c,FUN=0x70;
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
var PT=typesec([[[I32,I32],[I32]],[[],[I32]],[[I64],[I64]],[[F64,F64],[F64]],[[],[]],[[I32],[I32]]]);
var P=mod(PT,funcs([0,1,2,3,4,4,5,0,5]),tabs([[FUN,3]]),sec(5,vec([lim(1,100)])),exports([exp('add',0,0),exp('seven',0,1),exp('id64',0,2),exp('fadd',0,3),exp('boom',0,4),exp('spin',0,5),exp('neg',0,6),exp('div',0,7),exp('add2',0,0),exp('tab',1,0)]),sec(9,vec([[0,0x41,0,0x0b].concat(vec([[0],[1],[8]]))])),code([body([0x20,0,0x20,1,0x6a]),body([0x41,7]),body([0x20,0]),body([0x20,0,0x20,1,0xa0]),body([0x00]),body([0x03,0x40,0x0c,0x00,0x0b]),body([0x41,0,0x20,0,0x6b]),body([0x20,0,0x20,1,0x6d]),body([0x20,0,0x20,0,0x6a])]));
function CONS(ps,rs){var get=[];ps.forEach(function(_,i){get=get.concat([0x20,i])});return mod(typesec([[ps,rs]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),tabs([[FUN,2]]),exports([exp('call',0,1),exp('re',0,0),exp('re2',0,0),exp('tab',1,0)]),sec(9,vec([[0,0x41,0,0x0b].concat(vec([[0],[1]]))])),code([body(get.concat([0x10,0]))]))}
var CADD=CONS([I32,I32],[I32]),CSEVEN=CONS([],[I32]),CI64=CONS([I64],[I64]),CF64=CONS([F64,F64],[F64]),CVOID=CONS([],[]),CNEG=CONS([I32],[I32]);
var STARTI=mod(typesec([[[],[]]]),sec(2,vec([imp('env','f',[0,0])])),sec(8,[0]));
function p(){return inst(P).exports}
function c(m,f){return inst(m,{env:{f:f}}).exports}
t('var q=p(); return c(CADD,q.add).call(2,3);',function(){ var q=p(); return c(CADD,q.add).call(2,3); });
t('var q=p(); return c(CSEVEN,q.seven).call();',function(){ var q=p(); return c(CSEVEN,q.seven).call(); });
t('var q=p(); return c(CNEG,q.neg).call(5);',function(){ var q=p(); return c(CNEG,q.neg).call(5); });
t('var q=p(); return c(CI64,q.id64).call(123456789012345678n)+"";',function(){ var q=p(); return c(CI64,q.id64).call(123456789012345678n)+""; });
t('var q=p(); return c(CF64,q.fadd).call(1.5,2.25);',function(){ var q=p(); return c(CF64,q.fadd).call(1.5,2.25); });
t('var q=p(); return c(CADD,q.add).call(2147483647,1);',function(){ var q=p(); return c(CADD,q.add).call(2147483647,1); });
t('var q=p(); return c(CADD,q.add).call("7",1.9);',function(){ var q=p(); return c(CADD,q.add).call("7",1.9); });
t('var q=p(); return c(CADD,q.add).call();',function(){ var q=p(); return c(CADD,q.add).call(); });
t('var q=p(); return c(CI64,q.id64).call(1);',function(){ var q=p(); return c(CI64,q.id64).call(1); });
t('var q=p(); return c(CI64,q.id64).call(2n**64n+5n)+"";',function(){ var q=p(); return c(CI64,q.id64).call(2n**64n+5n)+""; });
t('var q=p(); var d=c(CADD,q.add); return [d.re===q.add,d.re2===q.add,d.re===d.re2];',function(){ var q=p(); var d=c(CADD,q.add); return [d.re===q.add,d.re2===q.add,d.re===d.re2]; });
t('var q=p(); var d=c(CADD,q.add); return [d.re.name,d.re.length,typeof d.re,d.re instanceof Function];',function(){ var q=p(); var d=c(CADD,q.add); return [d.re.name,d.re.length,typeof d.re,d.re instanceof Function]; });
t('var q=p(); var d=c(CADD,q.add); return [d.call===q.add,d.call===d.re,d.call.name,d.call.length];',function(){ var q=p(); var d=c(CADD,q.add); return [d.call===q.add,d.call===d.re,d.call.name,d.call.length]; });
t('var q=p(); var d=c(CADD,q.add); return [d.tab.get(0)===q.add,d.tab.get(0)===d.re,d.tab.get(1)===d.call];',function(){ var q=p(); var d=c(CADD,q.add); return [d.tab.get(0)===q.add,d.tab.get(0)===d.re,d.tab.get(1)===d.call]; });
t('var q=p(); var d=c(CADD,q.add2); return [d.re===q.add,d.re===q.add2];',function(){ var q=p(); var d=c(CADD,q.add2); return [d.re===q.add,d.re===q.add2]; });
t('var q=p(); var d=c(CSEVEN,q.seven); return [d.re===q.seven,d.re()];',function(){ var q=p(); var d=c(CSEVEN,q.seven); return [d.re===q.seven,d.re()]; });
t('var q=p(); var d=c(CADD,q.add); return [d.re(4,5),d.re2(6,7),d.tab.get(0)(1,1),d.tab.get(1)(3,4)];',function(){ var q=p(); var d=c(CADD,q.add); return [d.re(4,5),d.re2(6,7),d.tab.get(0)(1,1),d.tab.get(1)(3,4)]; });
t('var q=p(); var d=c(CADD,q.add); var e=c(CADD,d.re); return [e.re===q.add,e.call(1,2),e.tab.get(0)===q.add];',function(){ var q=p(); var d=c(CADD,q.add); var e=c(CADD,d.re); return [e.re===q.add,e.call(1,2),e.tab.get(0)===q.add]; });
t('var q=p(); var d=c(CADD,q.add); var e=c(CADD,d.re); var f=c(CADD,e.re2); return [f.re===q.add,f.call(8,9)];',function(){ var q=p(); var d=c(CADD,q.add); var e=c(CADD,d.re); var f=c(CADD,e.re2); return [f.re===q.add,f.call(8,9)]; });
t('var q=p(); var d=c(CADD,q.add); var e=c(CADD,d.call); return [e.re===d.call,e.re===q.add,e.call(10,11)];',function(){ var q=p(); var d=c(CADD,q.add); var e=c(CADD,d.call); return [e.re===d.call,e.re===q.add,e.call(10,11)]; });
t('var q=p(); var d=c(CADD,q.add), e=c(CADD,q.add); return [d.re===e.re,d.call===e.call,d.call(1,2)+e.call(3,4)];',function(){ var q=p(); var d=c(CADD,q.add), e=c(CADD,q.add); return [d.re===e.re,d.call===e.call,d.call(1,2)+e.call(3,4)]; });
t('var q=p(), r=p(); var d=c(CADD,q.add), e=c(CADD,r.add); return [d.re===e.re,d.re===q.add,e.re===r.add,e.call(1,1)];',function(){ var q=p(), r=p(); var d=c(CADD,q.add), e=c(CADD,r.add); return [d.re===e.re,d.re===q.add,e.re===r.add,e.call(1,1)]; });
t('var q=p(); var h=q.tab.get(2); var d=c(CNEG,h); return [d.re===h,d.re.name,d.call(21),d.tab.get(0)===h];',function(){ var q=p(); var h=q.tab.get(2); var d=c(CNEG,h); return [d.re===h,d.re.name,d.call(21),d.tab.get(0)===h]; });
t('var q=p(); var h=q.tab.get(2); var d=c(CNEG,h); return [d.re===q.tab.get(2),h(4)];',function(){ var q=p(); var h=q.tab.get(2); var d=c(CNEG,h); return [d.re===q.tab.get(2),h(4)]; });
t('var q=p(); var d=c(CADD,q.tab.get(0)); return [d.re===q.add,d.call(2,2)];',function(){ var q=p(); var d=c(CADD,q.tab.get(0)); return [d.re===q.add,d.call(2,2)]; });
t('var q=p(); return c(CSEVEN,q.add);',function(){ var q=p(); return c(CSEVEN,q.add); });
t('var q=p(); return c(CADD,q.seven);',function(){ var q=p(); return c(CADD,q.seven); });
t('var q=p(); return c(CNEG,q.add);',function(){ var q=p(); return c(CNEG,q.add); });
t('var q=p(); return c(CADD,q.neg);',function(){ var q=p(); return c(CADD,q.neg); });
t('var q=p(); return c(CI64,q.neg);',function(){ var q=p(); return c(CI64,q.neg); });
t('var q=p(); return c(CF64,q.add);',function(){ var q=p(); return c(CF64,q.add); });
t('var q=p(); return c(CVOID,q.seven);',function(){ var q=p(); return c(CVOID,q.seven); });
t('var q=p(); return c(CSEVEN,q.boom);',function(){ var q=p(); return c(CSEVEN,q.boom); });
t('var q=p(); return c(CADD,q.fadd);',function(){ var q=p(); return c(CADD,q.fadd); });
t('var q=p(); return c(CSEVEN,1);',function(){ var q=p(); return c(CSEVEN,1); });
t('var q=p(); return c(CSEVEN,undefined);',function(){ var q=p(); return c(CSEVEN,undefined); });
t('var q=p(); return c(CSEVEN,{});',function(){ var q=p(); return c(CSEVEN,{}); });
t('var q=p(); return c(CSEVEN,q.tab);',function(){ var q=p(); return c(CSEVEN,q.tab); });
t('var q=p(); return inst(CSEVEN,{env:{}});',function(){ var q=p(); return inst(CSEVEN,{env:{}}); });
t('var q=p(); return inst(CSEVEN,{});',function(){ var q=p(); return inst(CSEVEN,{}); });
t('var q=p(); var d=c(CVOID,q.boom); return d.call();',function(){ var q=p(); var d=c(CVOID,q.boom); return d.call(); });
t('var q=p(); var d=c(CVOID,q.boom); try{d.call()}catch(e){} return [d.call===q.boom,q.add(1,2)];',function(){ var q=p(); var d=c(CVOID,q.boom); try{d.call()}catch(e){} return [d.call===q.boom,q.add(1,2)]; });
t('var q=p(); var d=c(CVOID,q.boom); try{d.call()}catch(e){} try{d.call()}catch(e){return e.name+e.message}',function(){ var q=p(); var d=c(CVOID,q.boom); try{d.call()}catch(e){} try{d.call()}catch(e){return e.name+e.message} });
t('var q=p(); var d=c(CADD,q.div); return [d.call(7,2),d.call(-7,2)];',function(){ var q=p(); var d=c(CADD,q.div); return [d.call(7,2),d.call(-7,2)]; });
t('var q=p(); var d=c(CADD,q.div); return d.call(1,0);',function(){ var q=p(); var d=c(CADD,q.div); return d.call(1,0); });
t('var q=p(); var d=c(CADD,q.div); return d.call(-2147483648,-1);',function(){ var q=p(); var d=c(CADD,q.div); return d.call(-2147483648,-1); });
t('var q=p(); var d=c(CADD,q.div); try{d.call(1,0)}catch(e){} return [d.call(9,3),q.div(8,2)];',function(){ var q=p(); var d=c(CADD,q.div); try{d.call(1,0)}catch(e){} return [d.call(9,3),q.div(8,2)]; });
t('var q=p(); return inst(STARTI,{env:{f:q.boom}});',function(){ var q=p(); return inst(STARTI,{env:{f:q.boom}}); });
t('var q=p(); return inst(CVOID,{env:{f:q.boom}}).call;',function(){ var q=p(); return inst(CVOID,{env:{f:q.boom}}).call; });
t('var q=p(); var v=c(CVOID,q.boom); return [typeof v.call,v.call===q.boom];',function(){ var q=p(); var v=c(CVOID,q.boom); return [typeof v.call,v.call===q.boom]; });
t('var q=p(); var d=c(CADD,q.add); var t=new WebAssembly.Table({element:\'funcref\',initial:2}); t.set(0,d.re); t.set(1,d.call); return [t.get(0)===q.add,t.get(1)===d.call];',function(){ var q=p(); var d=c(CADD,q.add); var t=new WebAssembly.Table({element:'funcref',initial:2}); t.set(0,d.re); t.set(1,d.call); return [t.get(0)===q.add,t.get(1)===d.call]; });
t('var q=p(); var d=c(CADD,q.add); return [Object.getOwnPropertyNames(d.re),Object.getOwnPropertyNames(d.call)];',function(){ var q=p(); var d=c(CADD,q.add); return [Object.getOwnPropertyNames(d.re),Object.getOwnPropertyNames(d.call)]; });
t('var q=p(); var d=c(CADD,q.add); return [JSON.stringify(d.re),JSON.stringify({a:d.re})];',function(){ var q=p(); var d=c(CADD,q.add); return [JSON.stringify(d.re),JSON.stringify({a:d.re})]; });
t('var q=p(); var d=c(CADD,q.add); var o=Object.keys(d); return o;',function(){ var q=p(); var d=c(CADD,q.add); var o=Object.keys(d); return o; });
t('var q=p(); var d=c(CADD,q.add); d.re.extra=1; return [q.add.extra===undefined,d.re.extra,d.re2.extra];',function(){ var q=p(); var d=c(CADD,q.add); d.re.extra=1; return [q.add.extra===undefined,d.re.extra,d.re2.extra]; });
t('var q=p(); var d=c(CADD,q.add); q.add.mark=5; return [d.re.mark,d.call.mark,d.tab.get(0).mark];',function(){ var q=p(); var d=c(CADD,q.add); q.add.mark=5; return [d.re.mark,d.call.mark,d.tab.get(0).mark]; });
t('var q=p(); var d=c(CADD,q.add); var f=d.re; d=null; q=null; churn(); return [f(2,3),f.name,f.length,f instanceof Function];',function(){ var q=p(); var d=c(CADD,q.add); var f=d.re; d=null; q=null; churn(); return [f(2,3),f.name,f.length,f instanceof Function]; });
t('var f=(function(){return c(CADD,p().add)})(); churn(); return [f.call(2,3),f.re(1,2),f.re.name,f.re===f.tab.get(0),f.re2===f.re];',function(){ var f=(function(){return c(CADD,p().add)})(); churn(); return [f.call(2,3),f.re(1,2),f.re.name,f.re===f.tab.get(0),f.re2===f.re]; });
t('var f=(function(){var q=p(); var d=c(CADD,q.add); q=null; return d})(); churn(); churn(); var g=f.re; return [f.call(5,6),g===f.tab.get(0),g.name];',function(){ var f=(function(){var q=p(); var d=c(CADD,q.add); q=null; return d})(); churn(); churn(); var g=f.re; return [f.call(5,6),g===f.tab.get(0),g.name]; });
t('var f=(function(){return c(CNEG,p().tab.get(2))})(); churn(); return [f.call(8),f.re.name,f.re===f.tab.get(0),f.re(1)];',function(){ var f=(function(){return c(CNEG,p().tab.get(2))})(); churn(); return [f.call(8),f.re.name,f.re===f.tab.get(0),f.re(1)]; });
t('var n=0; for(var i=0;i<30;i++){var d=c(CADD,p().add); n+=d.call(i,1)} churn(); return n;',function(){ var n=0; for(var i=0;i<30;i++){var d=c(CADD,p().add); n+=d.call(i,1)} churn(); return n; });
t('var n=0; for(var i=0;i<30;i++){var q=p(); var d=c(CADD,q.add); var e=c(CADD,d.re); n+=e.call(i,1)} churn(); return n;',function(){ var n=0; for(var i=0;i<30;i++){var q=p(); var d=c(CADD,q.add); var e=c(CADD,d.re); n+=e.call(i,1)} churn(); return n; });
t('var q=p(); var d=c(CADD,q.add); var f=d.re; var wr=[f,d.call]; d=null; churn(); return [wr[0]===q.add,wr[1](3,3),wr[0](1,1)];',function(){ var q=p(); var d=c(CADD,q.add); var f=d.re; var wr=[f,d.call]; d=null; churn(); return [wr[0]===q.add,wr[1](3,3),wr[0](1,1)]; });
t('var q=p(); var d=c(CADD,q.add); churn(); return [d.re===q.add,d.call(1,2),d.tab.get(0)===q.add];',function(){ var q=p(); var d=c(CADD,q.add); churn(); return [d.re===q.add,d.call(1,2),d.tab.get(0)===q.add]; });
t('var q=p(); var d=c(CADD,q.add); var h=d.tab.get(1); d=null; churn(); return [h(2,2),h.name,h.length,h instanceof Function];',function(){ var q=p(); var d=c(CADD,q.add); var h=d.tab.get(1); d=null; churn(); return [h(2,2),h.name,h.length,h instanceof Function]; });
t('var q=p(); var d=c(CADD,q.add); d.tab.set(1,q.add); return [d.tab.get(1)===q.add,d.tab.get(0)===q.add];',function(){ var q=p(); var d=c(CADD,q.add); d.tab.set(1,q.add); return [d.tab.get(1)===q.add,d.tab.get(0)===q.add]; });
