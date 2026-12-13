// Programs for the differential tests of WebAssembly.Global objects of reference types (externref,
// funcref and its alias anyfunc). Every following t(...) line is independent and prints what the
// pinned native shell prints. tests/wasm_ref_global_vm.rs compares this engine with the recorded
// output, corpus.golden, and (ignored) with the live native shell.
// The modules are built by the helpers below. EXTM: imports an immutable externref global x and a
// mutable one m, defines three more (an immutable copy of x, a mutable null, a mutable copy of x) and
// an externref table, and has functions that move the references between them. START: a start
// function that copies x into m. FNCM: funcref globals set by ref.func (immutable, null and
// mutable), a funcref table and functions that move and call them. IMPF: an immutable funcref import
// and a table the function is stored in and called through. MUTF: a mutable funcref import.
function leb(n){var o=[];do{var b=n&127;n>>>=7;if(n)b|=128;o.push(b)}while(n);return o}
function nm(s){var o=[];for(var i=0;i<s.length;i++)o.push(s.charCodeAt(i));return leb(o.length).concat(o)}
function sec(id,b){return [id].concat(leb(b.length),b)}
function vec(items){var o=leb(items.length);items.forEach(function(x){o=o.concat(x)});return o}
function mod(){var o=[0,97,115,109,1,0,0,0];for(var i=0;i<arguments.length;i++)o=o.concat(arguments[i]);return new Uint8Array(o)}
var I32=0x7f,EXT=0x6f,FNC=0x70;
function types(ts){return sec(1,vec(ts.map(function(t){return [0x60].concat(vec(t[0]),vec(t[1]))})))}
function imp(m,n,desc){return nm(m).concat(nm(n),desc)}
function exp(n,k,i){return nm(n).concat([k,i])}
function body(code){var b=[0].concat(code,[0x0b]);return leb(b.length).concat(b)}
function funcs(ts){return sec(3,vec(ts.map(function(t){return [t]})))}
function glob(t,m,init){return [t,m].concat(init,[0x0b])}
var GET=0x23,SET=0x24,ISNULL=0xd1,TGET=0x25,TSET=0x26,CONST=0x41,NULLX=[0xd0,EXT],NULLF=[0xd0,FNC];
function reffunc(i){return [0xd2,i]}
// EXTM
var EXTM=mod(types([[[],[I32]],[[],[]]]),
  sec(2,vec([imp('e','x',[3,EXT,0]),imp('e','m',[3,EXT,1])])),
  funcs([0,0,1,1,1,1,0,1,1,1,0,1,0]),
  sec(4,vec([[EXT,0,2]])),
  sec(6,vec([glob(EXT,0,[GET,0]),glob(EXT,1,NULLX),glob(EXT,1,[GET,0])])),
  sec(7,vec([exp('x',3,0),exp('m',3,1),exp('c',3,2),exp('n',3,3),exp('d',3,4),exp('d2',3,4),exp('tab',1,0),
    exp('xnull',0,0),exp('mnull',0,1),exp('mx',0,2),exp('mtab',0,3),exp('tabm',0,4),exp('mnullify',0,5),exp('nnull',0,6),exp('nm',0,7),
    exp('nsel1',0,8),exp('nsel0',0,9),exp('t0null',0,10),exp('t0d',0,11),exp('dnull',0,12)])),
  sec(10,vec([
    body([GET,0,ISNULL]),body([GET,1,ISNULL]),body([GET,0,SET,1]),body([CONST,0,TGET,0,SET,1]),body([CONST,1,GET,1,TSET,0]),
    body(NULLX.concat([SET,1])),body([GET,3,ISNULL]),body([GET,1,SET,3]),
    body([GET,0,GET,1,CONST,1,0x1c,1,EXT,SET,3]),body([GET,0,GET,1,CONST,0,0x1c,1,EXT,SET,3]),
    body([CONST,0,TGET,0,ISNULL]),body([CONST,0,GET,4,TSET,0]),body([GET,4,ISNULL])])));
var START=mod(types([[[],[I32]],[[],[]]]),sec(2,vec([imp('e','x',[3,EXT,0]),imp('e','m',[3,EXT,1])])),funcs([0,1]),
  sec(7,vec([exp('m',3,1),exp('mnull',0,0)])),sec(8,[1]),
  sec(10,vec([body([GET,1,ISNULL]),body([GET,0,SET,1])])));
// FNCM
var FNCM=mod(types([[[],[I32]],[[],[]]]),funcs([0,0,1,0,0,1,1,1]),
  sec(4,vec([[FNC,0,2]])),
  sec(6,vec([glob(FNC,0,reffunc(0)),glob(FNC,1,NULLF),glob(FNC,1,reffunc(1))])),
  sec(7,vec([exp('g0',3,0),exp('g0b',3,0),exp('g1',3,1),exp('g1b',3,1),exp('g2',3,2),exp('tab',1,0),
    exp('f0',0,0),exp('f1',0,1),exp('gtab',0,2),exp('calltab',0,3),exp('g1null',0,4),exp('setf0',0,5),exp('copy2',0,6),exp('nullify',0,7)])),
  sec(10,vec([body([CONST,7]),body([CONST,9]),body([CONST,0,GET,1,TSET,0]),body([CONST,0,0x11,0,0]),body([GET,1,ISNULL]),
    body(reffunc(0).concat([SET,1])),body([GET,2,SET,1]),body(NULLF.concat([SET,1]))])));
// IMPF
var IMPF=mod(types([[[],[I32]],[[],[]]]),sec(2,vec([imp('e','f',[3,FNC,0])])),funcs([0,1,0,0]),
  sec(4,vec([[FNC,0,2]])),sec(6,vec([glob(FNC,1,[GET,0])])),
  sec(7,vec([exp('f',3,0),exp('f2',3,0),exp('g1',3,1),exp('tab',1,0),exp('fnull',0,0),exp('store',0,1),exp('call',0,2),exp('g1null',0,3)])),
  sec(10,vec([body([GET,0,ISNULL]),body([CONST,0,GET,0,TSET,0]),body([CONST,0,0x11,0,0]),body([GET,1,ISNULL])])));
// MUTF
var MUTF=mod(types([[[],[I32]]]),sec(2,vec([imp('e','mf',[3,FNC,1])])),funcs([0]),
  sec(7,vec([exp('mf',3,0),exp('mfnull',0,0)])),sec(10,vec([body([GET,0,ISNULL])])));
// IMPFN: imports the function e.f and exports a funcref global set to it, and the function again.
var IMPFN=mod(types([[[],[I32]]]),sec(2,vec([imp('e','f',[0,0])])),funcs([0]),
  sec(6,vec([glob(FNC,0,reffunc(0)),glob(FNC,1,reffunc(0))])),
  sec(7,vec([exp('g',3,0),exp('mg',3,1),exp('f',0,0),exp('own',0,1)])),
  sec(10,vec([body([CONST,3])])));
// REFFN: exports a function that takes an externref, which a script can import as a funcref global but not call.
var REFFN=mod(types([[[EXT],[]]]),funcs([0]),sec(7,vec([exp('f',0,0)])),sec(10,vec([body([])])));
function S(v){if(v===undefined)return 'undef';if(v===null)return 'null';if(typeof v==='function')return 'fn';if(typeof v==='object')return Array.isArray(v)?'['+v.map(S).join()+']':'obj';if(typeof v==='bigint')return v+'n';if(typeof v==='symbol')return 'sym';if(typeof v==='string')return JSON.stringify(v);return String(v)}
function t(l,f){try{print(l,'=>',S(f()))}catch(e){print(l,'!!',e.name+': '+e.message)}}
function G(v,m,a){return new WebAssembly.Global({value:v,mutable:m},a)}
function inst(b,i){return new WebAssembly.Instance(new WebAssembly.Module(b),i)}
function E(o){return inst(EXTM,{e:o}).exports}
function churn(){var a=[];for(var i=0;i<3000;i++)a.push({i:i,s:'x'+i});return a.length}
// construction of externref globals
t('ext default', ()=>G('externref',false).value);
t('ext default mutable', ()=>G('externref',true).value);
t('ext explicit undefined', ()=>G('externref',false,undefined).value);
t('ext null', ()=>G('externref',false,null).value);
t('ext object identity', ()=>{var o={a:1};var g=G('externref',false,o);return [g.value===o,g.value===g.value,g.value.a]});
t('ext array identity', ()=>{var o=[1,2];var g=G('externref',true,o);return [g.value===o,g.value.length]});
t('ext function identity', ()=>{var f=function(){return 5};var g=G('externref',true,f);return [g.value===f,g.value()]});
t('ext number', ()=>G('externref',false,5).value);
t('ext zero and negative zero', ()=>[Object.is(G('externref',false,0).value,0),Object.is(G('externref',false,-0).value,-0)]);
t('ext nan', ()=>Object.is(G('externref',false,NaN).value,NaN));
t('ext string', ()=>G('externref',false,'hi').value);
t('ext empty string', ()=>G('externref',false,'').value==='');
t('ext toString', ()=>{var g = G('externref', true, 1); g.toString = function () { return 'x' }; return String(g)});
t('ext boolean', ()=>[G('externref',false,true).value,G('externref',false,false).value]);
t('ext bigint', ()=>G('externref',false,2n**70n).value===2n**70n);
t('ext symbol identity', ()=>{var s=Symbol('s');return G('externref',false,s).value===s});
t('ext wasm global value', ()=>{var h=G('i32',false,4);return G('externref',false,h).value===h});
t('ext mutable writes', ()=>{var g=G('externref',true,1);var o={};var seen=[g.value];g.value=o;seen.push(g.value===o);g.value=null;seen.push(g.value);g.value=undefined;seen.push(g.value);g.value='s';seen.push(g.value);g.value=-0;seen.push(Object.is(g.value,-0));return seen});
t('ext write returns', ()=>{var g=G('externref',true);var r=(g.value=7);return [r,g.value]});
t('ext compound write', ()=>{var g=G('externref',true,3);g.value+=4;return g.value});
t('ext immutable write', ()=>{var g=G('externref',false,1);g.value=2});
t('ext immutable write same', ()=>{var o={};var g=G('externref',false,o);g.value=o});
t('ext mutable truthy', ()=>{var g=new WebAssembly.Global({value:'externref',mutable:'yes'},1);g.value=2;return g.value});
t('ext mutable falsy', ()=>{var g=new WebAssembly.Global({value:'externref',mutable:0},1);g.value=2});
t('ext second argument ignored extra', ()=>G('externref',false,1,2).value);
t('ext value of', ()=>{var o={};var g=G('externref',false,o);return [g.valueOf()===o,G('externref',false,3).valueOf(),G('externref',false,'s').valueOf(),G('externref',false,null).valueOf(),G('externref',false).valueOf()]});
t('ext to string', ()=>[String(G('externref',false,1)),''+G('externref',false,{}),`${G('externref',false,'x')}`]);
t('ext arithmetic number', ()=>{var g=G('externref',false,7);return [g+1,g*2,-g,g>3,g==7,g===7]});
t('ext arithmetic string', ()=>{var g=G('externref',false,'a');return [g+'b',g==='a',g=='a']});
t('ext arithmetic object', ()=>{var g=G('externref',false,{});return [g+1,g*2,g=='[object WebAssembly.Global]']});
t('ext arithmetic null undefined', ()=>[G('externref',false,null)+1,G('externref',false)+1,G('externref',false,null)==null]);
t('ext arithmetic symbol', ()=>{var g=G('externref',false,Symbol('q'));return g+1});
t('ext arithmetic bigint', ()=>{var g=G('externref',false,5n);return [g+1n,g==5n]});
t('ext in math', ()=>[Math.max(G('externref',false,3),2),isNaN(G('externref',false,'x'))]);
t('ext typeof value', ()=>[typeof G('externref',false,1).value,typeof G('externref',false,{}).value,typeof G('externref',false).value,typeof G('externref',false,null).value]);
t('ext own keys', ()=>[Object.keys(G('externref',false,1)).length,Object.getOwnPropertyNames(G('externref',false,1)).length]);
t('ext as property key', ()=>{var o={};o[G('externref',false,'k')]=1;return Object.keys(o)});
t('ext json', ()=>JSON.stringify([G('externref',false,1).value,G('externref',false,{a:2}).value]));
t('ext in array', ()=>{var o={};var a=[G('externref',false,o).value,G('externref',false,o).value];return a[0]===a[1]});
// construction of funcref globals
var A = inst(FNCM).exports;
var B = inst(FNCM).exports;
t('func default', ()=>[G('funcref',false).value,G('funcref',true).value,G('anyfunc',false).value,G('anyfunc',true).value]);
t('func explicit', ()=>[G('funcref',false,null).value,G('funcref',false,undefined).value,G('anyfunc',false,null).value]);
t('func identity', ()=>{var g=G('funcref',false,A.f0);return [g.value===A.f0,g.value===A.f1,g.value(),typeof g.value]});
t('func identity anyfunc', ()=>G('anyfunc',true,A.f1).value===A.f1);
t('func other instance', ()=>{var g=G('funcref',true,B.f1);return [g.value===B.f1,g.value===A.f1,g.value()]});
t('func from table', ()=>{var g=G('funcref',false,A.tab.get(0));return A.tab.get(0)===null});
t('func from global', ()=>{var g=G('funcref',false,A.g0.value);return [g.value===A.f0,g.value===A.g0.value]});
t('func js function', ()=>G('funcref',false,function(){}));
t('func js arrow', ()=>G('funcref',false,()=>1));
t('func number', ()=>G('funcref',false,1));
t('func zero', ()=>G('funcref',false,0));
t('func string', ()=>G('funcref',false,'f'));
t('func object', ()=>G('funcref',false,{}));
t('func array', ()=>G('funcref',false,[]));
t('func boolean', ()=>G('funcref',false,false));
t('func symbol', ()=>G('funcref',false,Symbol('s')));
t('func bigint', ()=>G('funcref',false,1n));
t('func wasm global', ()=>G('funcref',false,G('funcref',false)));
t('func mutable write', ()=>{var g=G('funcref',true);var seen=[g.value];g.value=A.f0;seen.push(g.value===A.f0);g.value=B.f1;seen.push(g.value===B.f1);g.value=null;seen.push(g.value);return seen});
t('func write undefined', ()=>{var g=G('funcref',true);g.value=undefined});
t('func write number', ()=>{var g=G('funcref',true);g.value=1});
t('func write js function', ()=>{var g=G('funcref',true);g.value=function(){}});
t('func write object', ()=>{var g=G('funcref',true);g.value={}});
t('func write failed keeps', ()=>{var g=G('funcref',true,A.f0);try{g.value=3}catch(e){}return g.value===A.f0});
t('func immutable write', ()=>{var g=G('funcref',false);g.value=null});
t('func immutable write bad', ()=>{var g=G('funcref',false);g.value=1});
t('func value of', ()=>{var g=G('funcref',false,A.f0);return [g.valueOf()===A.f0,G('funcref',false).valueOf()]});
t('func to string', ()=>[String(G('funcref',false,A.f0)),String(G('funcref',false))]);
t('func arithmetic', ()=>{var g=G('funcref',false);return [g+1,g==null,g*2]});
t('func call result', ()=>{var g=G('funcref',true,A.f0);var r=[g.value()];g.value=B.f1;r.push(g.value());return r});
t('bad type eqref', ()=>G('eqref',false));
t('bad type anyref', ()=>G('anyref',false));
t('bad type externref case', ()=>G('Externref',false));
t('bad type funcref case', ()=>G('FuncRef',false));
t('bad type nullfuncref', ()=>G('nullfuncref',false));
// defined and exported by an instance
t('defined externref exports', ()=>{var e=E({x:5,m:G('externref',true)});return [e.c.value,e.n.value,e.d.value,e.d===e.d2,e.c===e.x,e.n===e.m]});
t('defined externref exports object', ()=>{var o={};var e=E({x:o,m:G('externref',true)});return [e.c.value===o,e.d.value===o,e.x.value===o]});
t('defined immutable one per name', ()=>{var e=E({x:5,m:G('externref',true)});return [e.c===e.c,e.x===e.x,e.c.value]});
t('defined immutable write', ()=>{var e=E({x:5,m:G('externref',true)});e.c.value=1});
t('defined mutable write from js', ()=>{var e=E({x:5,m:G('externref',true)});var o={};e.n.value=o;return [e.nnull(),e.n.value===o,e.nm(),e.n.value===o]});
t('defined mutable write null', ()=>{var e=E({x:5,m:G('externref',true)});e.n.value=1;var a=e.nnull();e.n.value=null;return [a,e.nnull(),e.n.value]});
t('defined mutable undefined not null', ()=>{var e=E({x:5,m:G('externref',true)});e.n.value=undefined;return [e.nnull(),e.n.value]});
t('defined zero not null', ()=>{var e=E({x:5,m:G('externref',true)});e.n.value=0;return [e.nnull(),e.n.value]});
t('defined mutable write from wasm', ()=>{var o={};var e=E({x:o,m:G('externref',true)});var r=[e.nnull()];e.mx();e.nm();r.push(e.nnull(),e.n.value===o);return r});
t('defined copy of import', ()=>{var o={};var e=E({x:o,m:G('externref',true)});return [e.d.value===o,e.dnull(),e.c.value===o]});
t('defined copy of null import', ()=>{var e=E({x:null,m:G('externref',true)});return [e.d.value,e.dnull(),e.xnull()]});
t('defined copy of undefined import', ()=>{var e=E({x:undefined,m:G('externref',true)});return [e.d.value,e.dnull(),e.xnull()]});
t('select picks', ()=>{var x={},m={};var g=G('externref',true,m);var e=E({x:x,m:g});e.nsel1();var a=e.n.value===x;e.nsel0();return [a,e.n.value===m]});
t('select null', ()=>{var e=E({x:null,m:G('externref',true,{})});e.nsel1();return [e.nnull(),e.n.value]});
// imports and sharing
t('imports identity', ()=>{var x=G('externref',false,{}),m=G('externref',true,1);var e=E({x:x,m:m});return [e.x===x,e.m===m,e.x.value===x.value,e.xnull(),e.mnull()]});
t('imports plain value exports', ()=>{var e=E({x:'s',m:G('externref',true)});return [e.x.value,e.x===e.x,e.c.value]});
t('imports plain object', ()=>{var o={};var e=E({x:o,m:G('externref',true)});return [e.x.value===o,e.xnull()]});
t('imports plain null', ()=>{var e=E({x:null,m:G('externref',true)});return [e.x.value,e.xnull()]});
t('imports plain undefined', ()=>{var e=E({x:undefined,m:G('externref',true)});return [e.x.value,e.xnull()]});
t('imports plain zero and empty string', ()=>[E({x:0,m:G('externref',true)}).xnull(),E({x:'',m:G('externref',true)}).xnull()]);
t('imports plain symbol and bigint', ()=>{var s=Symbol('s');return [E({x:s,m:G('externref',true)}).x.value===s,E({x:3n,m:G('externref',true)}).x.value]});
t('imports plain function', ()=>{var f=function(){};return E({x:f,m:G('externref',true)}).x.value===f});
t('imports plain wasm function', ()=>E({x:A.f0,m:G('externref',true)}).x.value===A.f0);
t('imports wasm memory as value', ()=>{var m=new WebAssembly.Memory({initial:1});return E({x:m,m:G('externref',true)}).x.value===m});
t('imports shared mutable', ()=>{var m=G('externref',true,1);var a=E({x:5,m:m}),b=E({x:6,m:m});var o={};m.value=o;var r=[a.mnull(),b.mnull()];a.mx();r.push(m.value,b.m.value);b.mx();r.push(m.value);m.value=null;r.push(a.mnull(),b.mnull());return r});
t('imports mutable write from wasm', ()=>{var o={};var m=G('externref',true,1);var e=E({x:o,m:m});e.mx();return [m.value===o,e.m===m,e.mnull()]});
t('imports mutable null from wasm', ()=>{var m=G('externref',true,{});var e=E({x:5,m:m});e.mnullify();return [m.value,e.mnull()]});
t('imports mutable from table', ()=>{var o={};var e=E({x:5,m:G('externref',true)});e.tab.set(0,o);e.mtab();return [e.m.value===o,e.mnull()]});
t('imports mutable to table', ()=>{var o={};var m=G('externref',true,o);var e=E({x:5,m:m});e.tabm();return [e.tab.get(1)===o,e.tab.get(0),e.tab.length]});
t('imports table null entry', ()=>{var e=E({x:5,m:G('externref',true)});e.tab.set(0,null);e.mtab();return [e.mnull(),e.m.value]});
t('imports table undefined entry', ()=>{var e=E({x:5,m:G('externref',true)});return [e.tab.get(0),e.t0null()]});
t('imports table entry from global', ()=>{var o={};var e=E({x:o,m:G('externref',true)});e.t0d();return [e.tab.get(0)===o,e.t0null()]});
t('imports object kept by the global alone', ()=>{var m=G('externref',true,{k:41});var e=E({x:{k:1},m:m});churn();churn();return [m.value.k,e.x.value.k,e.d.value.k]});
t('imports shared across three', ()=>{var m=G('externref',true,null);var es=[E({x:1,m:m}),E({x:2,m:m}),E({x:3,m:m})];es[2].mx();return [m.value,es[0].mnull(),es[1].mnull()]});
t('imports two globals same', ()=>{var g=G('externref',true,{});var e=E({x:g,m:g});return [e.x===g,e.m===g]});
t('imports same global as immutable plain', ()=>{var g=G('externref',false,3);var e=E({x:g,m:G('externref',true)});return [e.x===g,e.x.value,e.d.value]});
t('imports wrong type funcref', ()=>E({x:G('funcref',false),m:G('externref',true)}));
t('imports wrong type i32', ()=>E({x:G('i32',false,1),m:G('externref',true)}));
t('imports wrong type i64', ()=>E({x:G('i64',false,1n),m:G('externref',true)}));
t('imports wrong mutability immutable given', ()=>E({x:5,m:G('externref',false)}));
t('imports wrong mutability mutable given', ()=>E({x:G('externref',true),m:G('externref',true)}));
t('imports mutable plain', ()=>E({x:5,m:1}));
t('imports mutable null', ()=>E({x:5,m:null}));
t('imports mutable undefined', ()=>E({x:5,m:undefined}));
t('imports mutable funcref given', ()=>E({x:5,m:G('funcref',true)}));
t('imports mutable i32 given', ()=>E({x:5,m:G('i32',true,1)}));
t('imports missing', ()=>E({x:5}));
t('imports missing first', ()=>E({m:G('externref',true)}));
t('imports error order', ()=>E({x:G('funcref',false),m:1}));
t('imports no module', ()=>inst(EXTM,{}));
t('imports start function', ()=>{var o={};var m=G('externref',true);var e=inst(START,{e:{x:o,m:m}}).exports;return [m.value===o,e.mnull(),e.m===m]});
t('imports start function null', ()=>{var m=G('externref',true,{});var e=inst(START,{e:{x:null,m:m}}).exports;return [m.value,e.mnull()]});
t('imports start function failed link keeps', ()=>{var m=G('externref',true,4);try{inst(START,{e:{x:G('funcref',false),m:m}})}catch(e){}return m.value});
// externref flows through two instances and a table
t('flows between instances', ()=>{var o={n:9};var m=G('externref',true);var a=E({x:o,m:m}),b=E({x:1,m:m});a.mx();b.tabm();return [b.tab.get(1)===o,b.tab.get(1).n]});
t('flows through exported table', ()=>{var o={};var a=E({x:o,m:G('externref',true)});a.mx();a.tabm();var b=E({x:1,m:G('externref',true)});b.tab.set(0,a.tab.get(1));b.mtab();return [b.m.value===o,b.tab.get(0)===o]});
// funcref globals of an instance
t('func exports', ()=>[A.g0.value===A.f0,A.g2.value===A.f1,A.g1.value,A.g0.value(),A.g2.value()]);
t('func exports identity', ()=>[A.g1===A.g1b,A.g0===A.g0b,A.g0===A.g0,A.g0.value===A.g0b.value]);
t('func export immutable write', ()=>{A.g0.value=null});
t('func set own function', ()=>{var a=inst(FNCM).exports;a.g1.value=a.f1;return [a.g1.value===a.f1,a.g1null()]});
t('func set null', ()=>{var a=inst(FNCM).exports;a.g1.value=a.f0;var r=[a.g1null()];a.g1.value=null;r.push(a.g1null(),a.g1.value);return r});
t('func set other instance', ()=>{var a=inst(FNCM).exports,b=inst(FNCM).exports;a.g1.value=b.f1;return [a.g1.value===b.f1,a.g1.value===a.f1,a.g1.value(),a.g1null()]});
t('func set same other twice', ()=>{var a=inst(FNCM).exports,b=inst(FNCM).exports;a.g1.value=b.f1;a.g1.value=b.f0;a.g1.value=b.f1;return [a.g1.value===b.f1,a.g1.value()]});
t('func set bad', ()=>{var a=inst(FNCM).exports;a.g1.value=1});
t('func set bad undefined', ()=>{var a=inst(FNCM).exports;a.g1.value=undefined});
t('func set bad js function', ()=>{var a=inst(FNCM).exports;a.g1.value=function(){}});
t('func set bad keeps', ()=>{var a=inst(FNCM).exports;a.g1.value=a.f0;try{a.g1.value={}}catch(e){}return a.g1.value===a.f0});
t('func wasm set', ()=>{var a=inst(FNCM).exports;a.setf0();return [a.g1.value===a.f0,a.g1null(),a.g1.value()]});
t('func wasm copy', ()=>{var a=inst(FNCM).exports;a.copy2();return [a.g1.value===a.f1,a.g1.value===a.g2.value]});
t('func wasm nullify', ()=>{var a=inst(FNCM).exports;a.setf0();a.nullify();return [a.g1.value,a.g1null()]});
t('func global to table and call', ()=>{var a=inst(FNCM).exports;a.setf0();a.gtab();return [a.tab.get(0)===a.f0,a.calltab()]});
t('func global to table null', ()=>{var a=inst(FNCM).exports;a.gtab();return [a.tab.get(0),a.tab.length]});
t('func global to table and call foreign', ()=>{var a=inst(FNCM).exports,b=inst(FNCM).exports;a.g1.value=b.f1;a.gtab();return [a.tab.get(0)===b.f1,a.calltab(),a.tab.get(0)===a.f1]});
t('func foreign function runs in its instance', ()=>{var a=inst(FNCM).exports,b=inst(FNCM).exports;b.setf0();a.g1.value=b.gtab;b.gtab();return [b.tab.get(0)===b.f0,a.g1.value===b.gtab]});
t('func global then table set from js', ()=>{var a=inst(FNCM).exports,b=inst(FNCM).exports;a.tab.set(0,b.f0);a.tab.set(1,a.f1);return [a.calltab(),a.tab.get(0)===b.f0,a.tab.get(1)===a.f1]});
t('func function holders alive', ()=>{var a=inst(FNCM).exports;var f;(function(){var b=inst(FNCM).exports;a.g1.value=b.f1;f=a.g1.value})();churn();churn();return [a.g1.value===f,f(),a.g1.value()]});
t('func host global holds', ()=>{var g=G('funcref',true,inst(FNCM).exports.f1);churn();churn();return [g.value(),typeof g.value]});
// funcref imports
t('func import null global', ()=>{var f=G('funcref',false);var e=inst(IMPF,{e:{f:f}}).exports;return [e.fnull(),e.f===f,e.f.value,e.g1.value,e.g1null(),e.f2===f]});
t('func import null plain', ()=>{var e=inst(IMPF,{e:{f:null}}).exports;return [e.fnull(),e.f.value,e.f===e.f,e.f===e.f2,e.g1.value]});
t('func import function plain', ()=>{var e=inst(IMPF,{e:{f:A.f1}}).exports;return [e.fnull(),e.f.value===A.f1,e.g1.value===A.f1,e.f.value(),e.g1null(),e.f===e.f2]});
t('func import function global', ()=>{var f=G('funcref',false,A.f0);var e=inst(IMPF,{e:{f:f}}).exports;return [e.fnull(),e.f===f,e.f2===f,e.f.value===A.f0,e.g1.value===A.f0,f.value===A.f0]});
t('func import instance global', ()=>{var e=inst(IMPF,{e:{f:A.g0}}).exports;return [e.f===A.g0,e.f.value===A.f0,e.g1.value===A.f0,e.fnull()]});
t('func import call through table', ()=>{var e=inst(IMPF,{e:{f:B.f1}}).exports;e.store();return [e.tab.get(0)===B.f1,e.call(),e.tab.length]});
t('func import call through table global', ()=>{var f=G('funcref',false,A.f0);var e=inst(IMPF,{e:{f:f}}).exports;e.store();return [e.call(),e.tab.get(0)===A.f0]});
t('func import call null', ()=>{var e=inst(IMPF,{e:{f:null}}).exports;e.store();return e.call()});
t('func import many', ()=>{var r=[];for(var i=0;i<20;i++){var b=inst(FNCM).exports;var e=inst(IMPF,{e:{f:b.f1}}).exports;e.store();r.push(e.call())}return r.join('')});
t('func import same function twice', ()=>{var e1=inst(IMPF,{e:{f:A.f0}}).exports,e2=inst(IMPF,{e:{f:A.f0}}).exports;e1.store();e2.store();return [e1.call(),e2.call(),e1.tab.get(0)===e2.tab.get(0)]});
t('func import wrong plain js function', ()=>inst(IMPF,{e:{f:function(){}}}));
t('func import wrong plain undefined', ()=>inst(IMPF,{e:{f:undefined}}));
t('func import wrong plain number', ()=>inst(IMPF,{e:{f:1}}));
t('func import wrong plain object', ()=>inst(IMPF,{e:{f:{}}}));
t('func import wrong plain string', ()=>inst(IMPF,{e:{f:'x'}}));
t('func import wrong plain memory', ()=>inst(IMPF,{e:{f:new WebAssembly.Memory({initial:1})}}));
t('func import wrong missing', ()=>inst(IMPF,{e:{}}));
t('func import wrong module', ()=>inst(IMPF,{}));
t('func import wrong type externref', ()=>inst(IMPF,{e:{f:G('externref',false)}}));
t('func import wrong type i32', ()=>inst(IMPF,{e:{f:G('i32',false,1)}}));
t('func import wrong mutability', ()=>inst(IMPF,{e:{f:G('funcref',true)}}));
t('func import mutable wrong type', ()=>inst(MUTF,{e:{mf:G('externref',true)}}));
t('func import mutable wrong mutability', ()=>inst(MUTF,{e:{mf:G('funcref',false)}}));
t('func import mutable plain null', ()=>inst(MUTF,{e:{mf:null}}));
t('func import mutable plain function', ()=>inst(MUTF,{e:{mf:A.f0}}));
t('func import mutable missing', ()=>inst(MUTF,{e:{}}));
// the shapes of the exported objects
t('global frozen exports', ()=>{var e=E({x:1,m:G('externref',true)});e.d=1;return typeof e.d});

t('func global of an imported function', ()=>{var e=inst(IMPFN,{e:{f:A.f1}}).exports;return [e.g.value===A.f1,e.mg.value===A.f1,e.f===A.f1,e.g.value(),e.own()]});
t('func global of an imported function set', ()=>{var e=inst(IMPFN,{e:{f:A.f1}}).exports;e.mg.value=e.own;var r=[e.mg.value===e.own,e.mg.value()];e.mg.value=B.f0;r.push(e.mg.value===B.f0,e.mg.value());e.mg.value=A.f1;r.push(e.mg.value===A.f1,e.mg.value===e.g.value);return r});
t('func call null global entry', ()=>{var a=inst(FNCM).exports;a.gtab();return a.calltab()});
t('func call wrong signature', ()=>{var a=inst(FNCM).exports,b=inst(FNCM).exports;a.g1.value=b.gtab;a.gtab();return a.calltab()});
t('func call after set to null', ()=>{var a=inst(FNCM).exports;a.setf0();a.gtab();a.nullify();a.gtab();return a.calltab()});
t('func table and global agree', ()=>{var a=inst(FNCM).exports,b=inst(FNCM).exports;a.g1.value=b.f1;a.gtab();a.tab.set(1,a.g1.value);return [a.tab.get(0)===a.tab.get(1),a.tab.get(1)===b.f1]});
t('ext into table constructor', ()=>{var o={};var g=G('externref',false,o);var tab=new WebAssembly.Table({element:'externref',initial:2},g.value);return [tab.get(0)===o,tab.get(1)===o]});
t('ext table value into global', ()=>{var o={};var tab=new WebAssembly.Table({element:'externref',initial:1},o);var g=G('externref',true,tab.get(0));return g.value===o});
t('func table value into global', ()=>{var tab=new WebAssembly.Table({element:'funcref',initial:1},A.f0);var g=G('funcref',true,tab.get(0));return [g.value===A.f0,g.value()]});
t('func global value into table', ()=>{var g=G('funcref',true,B.f1);var tab=new WebAssembly.Table({element:'funcref',initial:1},g.value);return [tab.get(0)===B.f1,tab.get(0)()]});
t('func global value into instance table', ()=>{var g=G('funcref',true,B.f1);var a=inst(FNCM).exports;a.tab.set(0,g.value);return [a.calltab(),a.tab.get(0)===B.f1]});
t('exports listing', ()=>{var e=E({x:1,m:G('externref',true)});return Object.keys(e).join()});
// ownership and collection
t('gc global alone holds', ()=>{var g=G('externref',true,{k:5});gc();churn();gc();return g.value.k});
t('gc global replaced value dropped holds new', ()=>{var g=G('externref',true,{k:1});g.value={k:2};gc();churn();return g.value.k});
t('gc instance alone holds', ()=>{var ex=E({x:{k:7},m:G('externref',true,{k:8})});gc();churn();return [ex.x.value.k,ex.d.value.k,ex.m.value.k]});
t('gc instance global written by wasm', ()=>{var ex=E({x:{k:3},m:G('externref',true)});ex.mx();ex.nm();gc();churn();gc();return [ex.n.value.k,ex.m.value.k]});
t('gc table entry from global', ()=>{var ex=E({x:{k:4},m:G('externref',true)});ex.t0d();gc();churn();return ex.tab.get(0).k});
t('gc cycle through global', ()=>{var o={};var g=G('externref',true,o);o.g=g;o=null;gc();churn();return g.value.g===g});
t('gc imported shared global outlives export', ()=>{var m=G('externref',true,{k:9});var ex=E({x:1,m:m});ex=null;gc();churn();return m.value.k});
t('gc exports outlive global handle', ()=>{var ex=(function(){return E({x:{k:6},m:G('externref',true,{k:7})})})();gc();churn();return [ex.x.value.k,ex.m.value.k]});
t('gc many globals', ()=>{var held=[];for(var i=0;i<40;i++)held.push(G('externref',true,{i:i}));for(var j=0;j<3000;j++)G('externref',true,{j:j});gc();churn();var ok=true;for(var i=0;i<40;i++)if(held[i].value.i!==i)ok=false;return ok});
t('gc handles are reused without aliasing', ()=>{var held=[];for(var i=0;i<30;i++)held.push(G('externref',false,{i:i}));for(var r=0;r<6;r++){for(var j=0;j<5000;j++)G('externref',true,{j:j});gc()}var ok=true;for(var i=0;i<30;i++)if(held[i].value.i!==i)ok=false;return ok});
t('gc many instances share one global', ()=>{var m=G('externref',true,{k:1});var es=[];for(var i=0;i<30;i++)es.push(E({x:{k:i},m:m}));gc();churn();var s=0;for(var i=0;i<30;i++)s+=es[i].x.value.k;return [s,m.value.k]});
t('gc function global keeps instance', ()=>{var g=(function(){var a=inst(FNCM).exports;return G('funcref',true,a.f1)})();gc();churn();gc();return g.value()});
t('gc function global in exported global keeps instance', ()=>{var g=(function(){var a=inst(FNCM).exports;a.g1.value=a.f1;return a.g1})();gc();churn();gc();return [g.value(),g.value.name]});
t('gc foreign function kept by importing instance', ()=>{var e=(function(){var b=inst(FNCM).exports;return inst(IMPF,{e:{f:b.f1}}).exports})();gc();churn();gc();e.store();return [e.call(),e.tab.get(0)()]});
t('gc foreign function kept by global of instance', ()=>{var a=inst(FNCM).exports;(function(){var b=inst(FNCM).exports;a.g1.value=b.f1})();gc();churn();gc();a.gtab();return [a.calltab(),a.g1.value()]});
t('gc instances in a loop', ()=>{var m=G('externref',true,{k:1});var n=0;for(var i=0;i<200;i++){var e=E({x:{k:i},m:m});n+=e.xnull()}gc();return [n,m.value.k]});
var cases=[];
function a(label,f){cases.push([label,f])}
function run(i){if(i>=cases.length)return;var label=cases[i][0];function next(tag,text){print(label,tag,text);run(i+1)}var r;try{r=cases[i][1]()}catch(e){next('!!',e.name+': '+e.message);return}Promise.resolve(r).then(function(v){next('=>',S(v))},function(e){next('!!',e.name+': '+e.message)})}
var FA = inst(FNCM).exports;
a('async bytes externref', ()=>{var o={n:1};var m=G('externref',true);return WebAssembly.instantiate(EXTM,{e:{x:o,m:m}}).then(r=>{var e=r.instance.exports;e.mx();return [e.x.value===o,e.m===m,m.value===o,e.d.value===o,e.mnull(),Object.keys(r).join()]})});
a('async module externref', ()=>{var o={n:1};var m=G('externref',true,null);return WebAssembly.instantiate(new WebAssembly.Module(EXTM),{e:{x:o,m:m}}).then(i=>{i.exports.mx();return [i.exports.x.value===o,m.value===o,i.exports.mnull()]})});
a('async compile then instantiate', ()=>{var o={};return WebAssembly.compile(EXTM).then(mod=>WebAssembly.instantiate(mod,{e:{x:o,m:G('externref',true)}})).then(i=>[i.exports.x.value===o,i.exports.c.value===o,i.exports.d.value===o])});
a('async plain values', ()=>WebAssembly.instantiate(EXTM,{e:{x:undefined,m:G('externref',true)}}).then(r=>[r.instance.exports.x.value,r.instance.exports.xnull()]));
a('async plain null', ()=>WebAssembly.instantiate(new WebAssembly.Module(EXTM),{e:{x:null,m:G('externref',true)}}).then(i=>[i.exports.x.value,i.exports.xnull()]));
a('async plain symbol', ()=>{var s=Symbol('s');return WebAssembly.instantiate(EXTM,{e:{x:s,m:G('externref',true)}}).then(r=>r.instance.exports.x.value===s)});
a('async start function bytes', ()=>{var o={};var m=G('externref',true);return WebAssembly.instantiate(START,{e:{x:o,m:m}}).then(r=>[m.value===o,r.instance.exports.mnull()])});
a('async start function module', ()=>{var o={};var m=G('externref',true);return WebAssembly.instantiate(new WebAssembly.Module(START),{e:{x:o,m:m}}).then(i=>[m.value===o,i.exports.mnull()])});
a('async link error type bytes', ()=>WebAssembly.instantiate(EXTM,{e:{x:G('funcref',false),m:G('externref',true)}}));
a('async link error type module', ()=>WebAssembly.instantiate(new WebAssembly.Module(EXTM),{e:{x:G('funcref',false),m:G('externref',true)}}));
a('async link error mutability', ()=>WebAssembly.instantiate(EXTM,{e:{x:G('externref',true),m:G('externref',true)}}));
a('async link error mutable plain', ()=>WebAssembly.instantiate(EXTM,{e:{x:1,m:1}}));
a('async link error missing', ()=>WebAssembly.instantiate(new WebAssembly.Module(EXTM),{e:{x:1}}));
a('async funcref import', ()=>WebAssembly.instantiate(IMPF,{e:{f:FA.f1}}).then(r=>{var e=r.instance.exports;e.store();return [e.call(),e.tab.get(0)===FA.f1,e.f.value===FA.f1,e.fnull()]}));
a('async funcref import module', ()=>WebAssembly.instantiate(new WebAssembly.Module(IMPF),{e:{f:G('funcref',false,FA.f0)}}).then(i=>{i.exports.store();return [i.exports.call(),i.exports.f.value===FA.f0]}));
a('async funcref import null', ()=>WebAssembly.instantiate(IMPF,{e:{f:null}}).then(r=>[r.instance.exports.fnull(),r.instance.exports.f.value]));
a('async funcref import bad', ()=>WebAssembly.instantiate(IMPF,{e:{f:function(){}}}));
a('async funcref import bad module', ()=>WebAssembly.instantiate(new WebAssembly.Module(IMPF),{e:{f:1}}));
a('async funcref import wrong type', ()=>WebAssembly.instantiate(IMPF,{e:{f:G('externref',false)}}));
a('async funcref import mutable', ()=>WebAssembly.instantiate(IMPF,{e:{f:G('funcref',true)}}));
a('async funcref globals', ()=>WebAssembly.instantiate(FNCM).then(r=>{var e=r.instance.exports;e.g1.value=FA.f1;e.gtab();return [e.g0.value===e.f0,e.g1.value===FA.f1,e.calltab(),e.tab.get(0)===FA.f1]}));
a('async funcref global set error', ()=>WebAssembly.instantiate(FNCM).then(r=>{r.instance.exports.g1.value=1}));
a('async construct in callback', ()=>WebAssembly.compile(EXTM).then(()=>{var g=G('externref',true,{k:3});return Promise.resolve().then(()=>{gc();return g.value.k})}));
a('async imports read when', ()=>{var imports={e:{x:{id:'first'},m:G('externref',true)}};var p=WebAssembly.instantiate(EXTM,imports);imports.e.x={id:'second'};return p.then(r=>r.instance.exports.x.value.id)});
a('async module imports read in call', ()=>{var imports={e:{x:{id:'first'},m:G('externref',true)}};var p=WebAssembly.instantiate(new WebAssembly.Module(EXTM),imports);imports.e.x={id:'second'};return p.then(i=>i.exports.x.value.id)});
a('async module import kept alive by request', ()=>{var imports={e:{x:{id:'kept'},m:G('externref',true)}};var p=WebAssembly.instantiate(new WebAssembly.Module(EXTM),imports);imports.e.x=null;imports.e=null;imports=null;gc();churn();gc();return p.then(i=>i.exports.x.value.id)});
a('async module plain string import kept', ()=>{var s='kept'+(1+1);var p=WebAssembly.instantiate(new WebAssembly.Module(EXTM),{e:{x:s,m:G('externref',true)}});s=null;gc();churn();return p.then(i=>i.exports.x.value)});
a('async bytes import kept alive by request', ()=>{var imports={e:{x:{id:'kept'},m:G('externref',true)}};var p=WebAssembly.instantiate(EXTM,imports);gc();churn();gc();return p.then(r=>r.instance.exports.x.value.id)});
a('async sequential shares global', ()=>{var m=G('externref',true,null);var o={};return WebAssembly.instantiate(EXTM,{e:{x:o,m:m}}).then(r=>{r.instance.exports.mx();return WebAssembly.instantiate(EXTM,{e:{x:1,m:m}})}).then(r=>[m.value===o,r.instance.exports.mnull(),r.instance.exports.m===m])});
a('async many requests pending', ()=>{var ps=[];var shared=G('externref',false,{k:1});for(var i=0;i<30;i++)ps.push(WebAssembly.instantiate(new WebAssembly.Module(EXTM),{e:{x:{k:i},m:G('externref',true)}}).then(i=>i.exports.x.value.k));gc();churn();return Promise.all(ps).then(v=>v.join())});
a('async many requests pending bytes', ()=>{var ps=[];for(var i=0;i<30;i++)ps.push(WebAssembly.instantiate(EXTM,{e:{x:{k:i},m:G('externref',true)}}).then(r=>r.instance.exports.x.value.k));gc();churn();return Promise.all(ps).then(v=>v.join())});
a('async rejected request releases', ()=>{var ps=[];for(var i=0;i<30;i++)ps.push(WebAssembly.instantiate(new WebAssembly.Module(EXTM),{e:{x:G('funcref',false),m:G('externref',true)}}).then(()=>'ok',e=>e.name));gc();return Promise.all(ps).then(v=>v.join())});
a('async value after loop', ()=>{var m=G('externref',true,{k:1});var n=0;function step(){if(n++==40)return m.value.k;return WebAssembly.instantiate(new WebAssembly.Module(EXTM),{e:{x:{k:n},m:m}}).then(step)}return step()});
run(0);
