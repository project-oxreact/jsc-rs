// Programs for the WebAssembly.Module.imports, exports and customSections differential tests. The
// part before the marker defines the modules (M, S, R, Z, E, I and the builders for malformed
// names); every test after it is independent and prints what the pinned native shell prints.
// tests/wasm_module_reflection_vm.rs compares this engine with the recorded output,
// corpus.golden, and (ignored) with the live native shell.
function t(l,f){try{print(l,'=>',JSON.stringify(f()));}catch(e){print(l,'!!',e.name+': '+e.message);}}
function leb(n){var o=[];do{var b=n&127;n>>>=7;if(n)b|=128;o.push(b)}while(n);return o}
function utf8(s){var o=[];for(var i=0;i<s.length;i++){var c=s.charCodeAt(i);if(c>=0xd800&&c<0xdc00){c=0x10000+((c-0xd800)<<10)+(s.charCodeAt(++i)-0xdc00)}
 if(c<128)o.push(c);else if(c<2048)o.push(192|c>>6,128|c&63);else if(c<65536)o.push(224|c>>12,128|c>>6&63,128|c&63);else o.push(240|c>>18,128|c>>12&63,128|c>>6&63,128|c&63)}return o}
function nm(s){var b=utf8(s);return leb(b.length).concat(b)}
function sec(id,b){return [id].concat(leb(b.length),b)}
function vec(items){var o=leb(items.length);items.forEach(function(x){o=o.concat(x)});return o}
function custom(name,payload){return sec(0,nm(name).concat(payload||[]))}
function mod(){var o=[0,97,115,109,1,0,0,0];for(var i=0;i<arguments.length;i++)o=o.concat(arguments[i]);return new Uint8Array(o)}
var I32=0x7f,I64=0x7e,F32=0x7d,F64=0x7c;
function typesec(ts){return sec(1,vec(ts.map(function(t){return [0x60].concat(vec(t[0].map(function(x){return [x]})),vec(t[1].map(function(x){return [x]})))})))}
function imp(m,n,desc){return nm(m).concat(nm(n),desc)}
var M = new WebAssembly.Module(mod(typesec([[[I32,I64],[F32]],[[],[]]]),
  sec(2,vec([imp('env','f',[0,0]),imp('env','g',[3,I32,1]),imp('envé','m',[2,1,1,5]),imp('x','t',[1,0x70,0,2]),imp('x','mm',[3,F64,0])])),
  sec(3,vec([[1]])),
  sec(7,vec([nm('run').concat([0,1]),nm('mem').concat([2,0]),nm('tab').concat([1,0]),nm('glob').concat([3,0])])),
  custom('a',[1,2,3]),custom('b',[]),custom('a',[9]),
  sec(10,vec([[2,0,0x0b]]))));
var S = new WebAssembly.Module(mod(custom('é',[1]),custom('€',[2]),custom('😀',[3]),custom('',[4]),custom('a\u0000b',[5]),custom('name',[]),custom('A',[6]),custom('a',[7]),custom('sourceMappingURL',[0]),custom('metadata.code.branch_hint',[1,2])));
function q(n){return WebAssembly.Module.customSections(S,n).map(function(b){return Array.from(new Uint8Array(b))})}
var E=new WebAssembly.Module(mod(typesec([[[],[]]]),sec(3,vec([[0]])),sec(7,vec([nm('é€😀').concat([0,0]),nm('').concat([0,0]),nm('b').concat([0,0])])),sec(10,vec([[2,0,0x0b]]))));
var I=new WebAssembly.Module(mod(typesec([[[],[]]]),sec(2,vec([imp('','',[0,0]),imp('é','😀',[0,0]),imp('a','a',[0,0]),imp('a','a',[0,0])]))));
var R = new WebAssembly.Module(mod(typesec([[[I32,I64,F32,F64],[I32,I64]],[[],[]]]),
  sec(2,vec([imp('a','tf',[1,0x70,1,1,9]),imp('a','te',[1,0x6f,0,1]),imp('a','gr',[3,0x70,0]),imp('a','ge',[3,0x6f,1]),imp('a','mm',[2,0,0]),imp('a','fn',[0,0])])),
  sec(3,vec([[1],[1]])),
  sec(4,vec([[0x70,0,3]])),
  sec(6,vec([[I64,1,0x42,0,0x0b],[F32,0,0x43,0,0,0,0,0x0b]])),
  sec(7,vec([nm('f1').concat([0,1]),nm('f2').concat([0,2]),nm('t').concat([1,1]),nm('mem').concat([2,0]),nm('g0').concat([3,0]),nm('g2').concat([3,2]),nm('g3').concat([3,3]),nm('imp').concat([0,0]),nm('tfi').concat([1,0])])),
  sec(8,[1]),
  sec(9,vec([[0,0x41,0,0x0b,1,1]])),
  sec(12,[1]),
  sec(10,vec([[2,0,0x0b],[2,0,0x0b]])),
  sec(11,vec([[0,0x41,0,0x0b,2,65,66]])),
  custom('name',[0,1,0]),custom('x',[1]),custom('x',[])));
var Z=new WebAssembly.Module(mod(custom('a',[1]),typesec([[[],[]]]),custom('b',[2]),sec(3,vec([[0]])),custom('a',[3]),sec(10,vec([[2,0,0x0b]])),custom('a',[4,5]),custom('end',[])));
function raw(bytes){return [bytes.length].concat(bytes)}
var BAD={overlong:[0xc0,0x80],surr:[0xed,0xa0,0x80],big:[0xf4,0x90,0x80,0x80],trunc:[0xe2,0x82],cont:[0x80],ff:[0xff],ok2:[0xc2,0xa9],ok4:[0xf0,0x9f,0x98,0x80],maxcp:[0xf4,0x8f,0xbf,0xbf],nonchar:[0xef,0xbf,0xbe],bom:[0xef,0xbb,0xbf],latin:[0xe9]};
function cust(b){return new Uint8Array([0,97,115,109,1,0,0,0,0,b.length+2].concat(raw(b),[1]))}
function impm(b){var n=raw(b);var body=[1].concat(n,[1,102,0,0]);var t=[1,4,1,0x60,0,0];return new Uint8Array([0,97,115,109,1,0,0,0].concat([1,4,1,0x60,0,0],[2,body.length],body))}
function expm(b){var n=raw(b);var body=[1].concat(n,[0,0]);return new Uint8Array([0,97,115,109,1,0,0,0,1,4,1,0x60,0,0,3,2,1,0,7,body.length].concat(body,[10,4,1,2,0,0x0b]))}
var U = new WebAssembly.Module(mod(custom('\ufffd', [1]), custom('\ud7ff', [2]), custom('\ue000', [3])));
// ---- tests ----
t('imports',()=>WebAssembly.Module.imports(M));
t('exports',()=>WebAssembly.Module.exports(M));
t('cs a',()=>WebAssembly.Module.customSections(M,'a').map(function(b){return Array.from(new Uint8Array(b))}));
t('cs b',()=>WebAssembly.Module.customSections(M,'b').map(function(b){return b.byteLength}));
t('cs none',()=>WebAssembly.Module.customSections(M,'zz'));
t('cs copy',()=>{var x=WebAssembly.Module.customSections(M,'a');new Uint8Array(x[0])[0]=99;return Array.from(new Uint8Array(WebAssembly.Module.customSections(M,'a')[0]))});
t('cs distinct',()=>WebAssembly.Module.customSections(M,'a')[0]===WebAssembly.Module.customSections(M,'a')[0]);
t('cs 1arg',()=>WebAssembly.Module.customSections(M));
t('cs 0arg',()=>WebAssembly.Module.customSections());
t('cs undef name',()=>WebAssembly.Module.customSections(M,undefined));
t('cs num name',()=>WebAssembly.Module.customSections(M,1));
t('cs sym',()=>WebAssembly.Module.customSections(M,Symbol()));
t('cs bad mod',()=>WebAssembly.Module.customSections({},'a'));
t('cs bad mod2',()=>WebAssembly.Module.customSections(1,'a'));
t('im none',()=>WebAssembly.Module.imports());
t('im obj',()=>WebAssembly.Module.imports({}));
t('im inst',()=>WebAssembly.Module.imports(new WebAssembly.Instance(new WebAssembly.Module(mod()))));
t('im bytes',()=>WebAssembly.Module.imports(mod()));
t('ex none',()=>WebAssembly.Module.exports());
t('ex obj',()=>WebAssembly.Module.exports(null));
t('ex mem',()=>WebAssembly.Module.exports(new WebAssembly.Memory({initial:1})));
t('empty',()=>[WebAssembly.Module.imports(new WebAssembly.Module(mod())),WebAssembly.Module.exports(new WebAssembly.Module(mod())),WebAssembly.Module.customSections(new WebAssembly.Module(mod()),'')]);
t('new',()=>new WebAssembly.Module.imports(M));
t('extra args',()=>WebAssembly.Module.imports(M,1,2).length);
t('keys',()=>Object.keys(WebAssembly.Module.imports(M)[0]));
t('keys ex',()=>Object.keys(WebAssembly.Module.exports(M)[0]));
t('isArray',()=>Array.isArray(WebAssembly.Module.imports(M)));
t('proto',()=>Object.getPrototypeOf(WebAssembly.Module.imports(M)[0])===Object.prototype);
t('props',()=>Object.getOwnPropertyDescriptor(WebAssembly.Module.imports(M)[0],'kind'));
t('frozen',()=>Object.isFrozen(WebAssembly.Module.imports(M)));
t('e utf16',()=>q('é'));
t('e latin1 view',()=>q('Ã©'));
t('euro',()=>q('€'));
t('euro latin1 view',()=>q('â\u0082¬'));
t('emoji',()=>q('😀'));
t('emoji lone',()=>q('\ud83d'));
t('emoji latin',()=>q('ð\u009f\u0098\u0080'));
t('empty',()=>q(''));
t('nul',()=>q('a\u0000b'));
t('nul2',()=>q('a'));
t('case',()=>q('a')+'|'+q('A'));
t('name',()=>q('name'));
t('smu',()=>q('sourceMappingURL'));
t('bh',()=>q('metadata.code.branch_hint'));
t('bad mod then name',()=>{var l=[];try{WebAssembly.Module.customSections({}, {toString(){l.push('ts');return 'a'}})}catch(e){l.push(e.name)}return l});
t('one arg obj',()=>{var l=[];try{WebAssembly.Module.customSections({toString(){l.push('ts');return 'a'}})}catch(e){l.push(e.message)}return l});
t('null',()=>q(null));
t('arr',()=>q(['a']));
t('bigint',()=>q(5n));
t('imports invalid utf8',()=>new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,0,5,2,0xc3,0x28,1])));
t('imports 2 invalid',()=>new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,0,4,1,0xff,1,2])));
t('export names',()=>WebAssembly.Module.exports(E));
t('import names',()=>WebAssembly.Module.imports(I));
t('rich imports',()=>WebAssembly.Module.imports(R));
t('rich exports',()=>WebAssembly.Module.exports(R));
t('rich cs',()=>WebAssembly.Module.customSections(R,'x').map(function(b){return b.byteLength}));
t('rich cs name',()=>WebAssembly.Module.customSections(R,'name').map(function(b){return b.byteLength}));
t('order',()=>WebAssembly.Module.customSections(Z,'a').map(function(b){return Array.from(new Uint8Array(b))}));
t('no new on instance',()=>{var i=new WebAssembly.Instance(Z);return WebAssembly.Module.customSections(Z,'end').length});
t('computed key',()=>WebAssembly.Module['imports'](R).length);
t('computed module',()=>WebAssembly['Module'].imports(R).length);
t('computed both',()=>WebAssembly['Module']['exports'](R).length);
t('optional call',()=>WebAssembly.Module.imports?.(R).length);
t('paren',()=>(WebAssembly.Module).imports(R).length);
t('shadow',()=>{var WebAssembly={Module:{imports:function(){return 'mine'}}};return WebAssembly.Module.imports(1)});
t('shadow param',()=>(function(WebAssembly){return WebAssembly.Module.exports(1)})({Module:{exports:function(){return 'p'}}}));
t('inst arg',()=>WebAssembly.Module.exports(new WebAssembly.Instance(Z)));
t('two modules same',()=>WebAssembly.Module.imports(R)===WebAssembly.Module.imports(R));
t('mutate result',()=>{var a=WebAssembly.Module.exports(R);a[0].name='zz';a.push(1);return [WebAssembly.Module.exports(R)[0].name,WebAssembly.Module.exports(R).length]});
t('descr write',()=>{var a=WebAssembly.Module.exports(R)[0];a.extra=1;delete a.kind;return Object.keys(a)});
t('JSON',()=>JSON.stringify(WebAssembly.Module.imports(Z)));
t('sorted keys',()=>Object.getOwnPropertyNames(WebAssembly.Module.imports(R)[0]));
t('cs buffer props',()=>{var b=WebAssembly.Module.customSections(R,'x')[0];return [b.byteLength,b.resizable,b.maxByteLength,b.detached,String(b)]});
t('cs buffer view',()=>{var b=WebAssembly.Module.customSections(Z,'a')[2];var u=new Uint8Array(b);u[0]=9;return [u.length,Array.from(new Uint8Array(WebAssembly.Module.customSections(Z,'a')[2]))]});
t('cs resize',()=>{var b=WebAssembly.Module.customSections(Z,'a')[2];return b.resize(1)});
t('fn name arg',()=>{var i=new WebAssembly.Instance(Z);return WebAssembly.Module.customSections(Z,i)});
t('mem name arg',()=>WebAssembly.Module.customSections(Z,new WebAssembly.Memory({initial:1})));
t('global name arg',()=>WebAssembly.Module.customSections(Z,new WebAssembly.Global({value:'i32'},1)));
t('module name arg',()=>WebAssembly.Module.customSections(Z,Z));
t('arr name',()=>WebAssembly.Module.customSections(Z,['a','b']).length);
t('true name',()=>WebAssembly.Module.customSections(Z,true).length);
t('big name',()=>WebAssembly.Module.customSections(Z,'a'.repeat(100000)).length);
t('4 args',()=>WebAssembly.Module.customSections(Z,'a',1,2).length);
t('call w/o new',()=>WebAssembly.Module.customSections(Z,'end').length);
t('new cs',()=>new WebAssembly.Module.customSections(Z,'end'));
t('new ex',()=>new WebAssembly.Module.exports(Z));
t('empty bytes module',()=>WebAssembly.Module.imports(new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0]))).length);
Object.keys(BAD).forEach(function(k){
 t('cust '+k,()=>{var m=new WebAssembly.Module(cust(BAD[k]));return WebAssembly.Module.customSections(m,'©').length+'/'+WebAssembly.Module.customSections(m,'😀').length+'/'+WebAssembly.Module.customSections(m,'\ud83d').length});
 t('imp '+k,()=>WebAssembly.Module.imports(new WebAssembly.Module(impm(BAD[k]))));
 t('exp '+k,()=>WebAssembly.Module.exports(new WebAssembly.Module(expm(BAD[k]))));
});
t('replacement char', () => [WebAssembly.Module.customSections(U, '\ufffd').length, WebAssembly.Module.customSections(U, '\ud83d').length, WebAssembly.Module.customSections(U, '\ude00').length, WebAssembly.Module.customSections(U, '\ud7ff').length, WebAssembly.Module.customSections(U, '\ue000').length]);
t('cs transfer',()=>{var b=WebAssembly.Module.customSections(M,'a')[0];var c=b.transfer();return [b.byteLength,c.byteLength,b.detached,c.detached,new Uint8Array(c).length]});
t('cs ctor',()=>WebAssembly.Module.customSections(M,'a')[0].constructor===ArrayBuffer);
