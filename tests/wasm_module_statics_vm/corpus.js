// Programs for the WebAssembly.Module.imports, exports and customSections function objects: their
// descriptors, names and lengths, calls through aliases, call, apply and Reflect, replaced statics,
// subclasses, the name conversion of customSections with hooks that throw, results of other realms,
// and many calls with collections. The part before the marker defines the modules and helpers; every
// test after it is independent and prints what the pinned native shell prints.
// tests/wasm_module_statics_vm.rs compares this engine with the recorded output (the .golden file
// next to it) and, ignored, with the live native shell.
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
var MI = WebAssembly.Module.imports, ME = WebAssembly.Module.exports, MC = WebAssembly.Module.customSections;
var o = createGlobalObject(), OM = o.WebAssembly.Module;
function cs(n){ return WebAssembly.Module.customSections(Z, n).map(function(b){ return Array.from(new Uint8Array(b)) }) }
function rd(b){ return Array.from(new Uint8Array(b)) }
// ---- tests ----

t('same fn', ()=>[MI === WebAssembly.Module.imports, ME === WebAssembly.Module.exports, MC === WebAssembly.Module.customSections, MI === ME]);
t('names', ()=>[MI.name, MI.length, ME.name, ME.length, MC.name, MC.length, typeof MI.prototype]);
t('own props', ()=>[MI,ME,MC].map(f=>Object.getOwnPropertyNames(f).join()));
t('unbound', ()=>[MI(M).length, ME(M).length, MC(Z,'a').length]);
t('call null', ()=>[MI.call(null, M).length, ME.call(1, M).length, MC.call('x', Z, 'a').length]);
t('apply', ()=>[MI.apply(undefined, [M]).length, ME.apply({}, [M]).length, MC.apply(null, [Z, 'b']).length]);
t('reflect apply', ()=>[Reflect.apply(MI, null, [M]).length, Reflect.apply(MC, 3, [Z, 'a']).length]);
t('borrowed', ()=>{ var o2 = { imports: MI, exports: ME, customSections: MC }; return [o2.imports(M).length, o2.exports(M).length, o2.customSections(Z,'a').length] });
t('destructure', ()=>{ var { imports, exports, customSections } = WebAssembly.Module; return [imports(M).length, exports(M).length, customSections(Z, 'a').length] });
t('new', ()=>new MI(M));
t('new ex', ()=>new ME(M));
t('new cs', ()=>new MC(Z, 'a'));
t('subclass inherit', ()=>{ class X extends WebAssembly.Module {} return [X.imports === MI, X.imports(M).length, X.exports(M).length, X.customSections(Z,'a').length] });
t('subclass override', ()=>{ class X extends WebAssembly.Module { static imports(m){ return ['sub'].concat(super.imports(m).map(d=>d.name)) } static customSections(m, n){ return super.customSections(m, n).length + 100 } } return [X.imports(M), X.exports(M).length, X.customSections(Z,'a')] });
t('create', ()=>Object.create(WebAssembly.Module).imports(M).length);
t('setPrototypeOf', ()=>{ function F(){}; Object.setPrototypeOf(F, WebAssembly.Module); return F.exports(M).length });
t('assign by name', ()=>{ var f = WebAssembly.Module.imports; WebAssembly.Module.imports = function(){ return 'x' }; var r = [WebAssembly.Module.imports(), WebAssembly.Module.imports(M), MI(M).length]; WebAssembly.Module.imports = f; return r });
t('assign direct', ()=>{ var f = WebAssembly.Module.imports; WebAssembly.Module.imports = function(m){ return 'mine ' + typeof m }; var r = WebAssembly.Module.imports(M); WebAssembly.Module.imports = f; return [r, WebAssembly.Module.imports(M).length] });
t('assign exports', ()=>{ var f = WebAssembly.Module.exports; WebAssembly.Module.exports = function(){ return 'x' }; var r = WebAssembly.Module.exports(M); WebAssembly.Module.exports = f; return r });
t('assign cs', ()=>{ var f = WebAssembly.Module.customSections; WebAssembly.Module.customSections = function(m, n){ return 'cs ' + n }; var r = WebAssembly.Module.customSections(Z, 'a'); WebAssembly.Module.customSections = f; return r });
t('delete', ()=>{ var f = WebAssembly.Module.imports; var d = delete WebAssembly.Module.imports; var r = [d, typeof WebAssembly.Module.imports]; WebAssembly.Module.imports = f; return r });
t('define getter', ()=>{ var d = Object.getOwnPropertyDescriptor(WebAssembly.Module, 'exports'); var n = 0; Object.defineProperty(WebAssembly.Module, 'exports', { get(){ n++; return function(){ return 'g' } }, configurable: true }); var r = [WebAssembly.Module.exports(M), n]; Object.defineProperty(WebAssembly.Module, 'exports', d); return r.concat(WebAssembly.Module.exports(M).length) });
t('namespace swap', ()=>{ var W = WebAssembly; var r = []; try { WebAssembly = { Module: { imports(){ return 'sw' } } }; r.push(WebAssembly.Module.imports(M)) } finally { WebAssembly = W } return r.concat(WebAssembly.Module.imports(M).length) });
t('module swap', ()=>{ var Mod = WebAssembly.Module; WebAssembly.Module = { exports(){ return 'mx' } }; var r = WebAssembly.Module.exports(M); WebAssembly.Module = Mod; return r });
t('proto swap', ()=>{ var P = Object.getPrototypeOf(WebAssembly.Module); var r = []; Object.setPrototypeOf(WebAssembly.Module, { extra: 1 }); r.push(WebAssembly.Module.extra, WebAssembly.Module.imports(M).length); Object.setPrototypeOf(WebAssembly.Module, P); return r });
t('results fresh', ()=>{ var a = MI(M), b = MI(M); return [a === b, a[0] === b[0], Array.isArray(a), Object.getPrototypeOf(a) === Array.prototype, Object.getPrototypeOf(a[0]) === Object.prototype] });
t('results mutable', ()=>{ var a = MI(M); a[0].extra = 1; a.length = 0; a.push(5); return [MI(M).length, MI(M)[0].extra, JSON.stringify(a)] });
t('descriptor shape', ()=>{ var d = Object.getOwnPropertyDescriptors(MI(M)[0]); return Object.keys(d).map(k => k + ':' + [d[k].writable, d[k].enumerable, d[k].configurable].join('') ) });
t('export shape', ()=>Object.keys(ME(M)[0]).join());
t('cs shape', ()=>{ var b = MC(Z, 'a')[0]; return [b instanceof ArrayBuffer, b.byteLength, Object.getPrototypeOf(b) === ArrayBuffer.prototype, b.resizable, b.maxByteLength, b.detached] });
t('cs empty section', ()=>MC(M, 'b').map(b => b.byteLength));
t('cs copies', ()=>{ var a = MC(Z, 'a'), b = MC(Z, 'a'); new Uint8Array(a[0])[0] = 99; return [a[0] === b[0], rd(b[0]), rd(MC(Z,'a')[0])] });
t('cs order', ()=>MC(Z, 'a').map(rd));
t('args missing', ()=>MC());
t('args missing 1', ()=>MC(Z));
t('args missing hook', ()=>MC({}, { toString(){ throw new Error('h') } }));
t('module check first', ()=>MC(1, { toString(){ throw new Error('hook') } }));
t('module check obj', ()=>MC({}, 'a'));
t('imports bad', ()=>[undefined, null, 1, 'x', {}, [], WebAssembly, new WebAssembly.Memory({initial:0})].map(function(v){ try { MI(v); return 'ok' } catch (e) { return e.name + ':' + e.message } }));
t('exports bad', ()=>[undefined, null, 1, 'x', {}, []].map(function(v){ try { ME(v); return 'ok' } catch (e) { return e.name + ':' + e.message } }));
t('imports no args', ()=>MI());
t('imports extra args', ()=>MI(M, 1, 2).length);
t('name string', ()=>MC(Z, new String('a')).length);
t('name toString', ()=>{ var l = []; var r = MC(Z, { toString(){ l.push('ts'); return 'a' }, valueOf(){ l.push('vo'); return 'b' } }); return [r.length, l] });
t('name valueOf only', ()=>{ var l = []; var r = MC(Z, { valueOf(){ l.push('vo'); return 'b' } }); return [r.length, l] });
t('name toPrimitive', ()=>{ var l = []; var r = MC(Z, { [Symbol.toPrimitive](h){ l.push(h); return 'a' } }); return [r.length, l] });
t('name throws', ()=>MC(Z, { toString(){ throw new RangeError('boom') } }));
t('name throws non-error', ()=>{ try { MC(Z, { toString(){ throw 42 } }) } catch (e) { return e } });
t('name symbol', ()=>MC(Z, Symbol('a')));
t('name bigint', ()=>MC(Z, 1n).length);
t('name undefined', ()=>MC(Z, undefined).length);
t('name null', ()=>MC(Z, null).length);
t('name number', ()=>MC(Z, 1).length);
t('name bool', ()=>MC(Z, true).length);
t('name array', ()=>MC(Z, ['a']).length);
t('name array 2', ()=>MC(Z, ['a', 'b']).length);
t('name returns object', ()=>MC(Z, { toString(){ return {} }, valueOf(){ return {} } }));
t('name object toString object valueOf str', ()=>MC(Z, { toString(){ return {} }, valueOf(){ return 'a' } }).length);
t('name hook order', ()=>{ var l = []; try { MC({ get x(){ l.push('x') } }, { toString(){ l.push('n'); return 'a' } }) } catch (e) { l.push(e.name) } return l });
t('name hook count', ()=>{ var n = 0; MC(Z, { toString(){ n++; return 'a' } }); return n });
t('name hook reenters', ()=>{ var r; MC(Z, { toString(){ r = MC(Z, 'b').length; return 'a' } }); return r });
t('name hook calls imports', ()=>MC(Z, { toString(){ return MI(M)[0].name.slice(0, 0) + 'a' } }).length);
t('name hook replaces fn', ()=>{ var f = WebAssembly.Module.customSections; var r = MC(Z, { toString(){ WebAssembly.Module.customSections = function(){ return 'rep' }; return 'a' } }).length; WebAssembly.Module.customSections = f; return r });
t('name hook mutates module list', ()=>{ var held = []; var r = MC(Z, { toString(){ for (var i = 0; i < 5; i++) held.push(MC(Z, 'a')); return 'a' } }).length; return [r, held.length] });
t('name hook gc', ()=>MC(Z, { toString(){ gc(); return 'a' } }).length);
t('name hook returns rope', ()=>MC(S, { toString(){ return 'na' + 'me' } }).length);
t('name lone surrogate', ()=>MC(S, '\ud800').length);
t('name nul', ()=>MC(S, 'a\u0000b').length);
t('name unicode', ()=>[MC(S, 'é').length, MC(S, '€').length, MC(S, '😀').length, MC(S, '').length]);
t('name via call', ()=>MC.call(null, Z, { toString(){ return 'a' } }).length);
t('name via apply', ()=>MC.apply(null, [Z, { toString(){ return 'a' } }]).length);
t('name via reflect', ()=>Reflect.apply(MC, null, [Z, { toString(){ return 'a' } }]).length);
t('name via spread', ()=>MC(...[Z, { toString(){ return 'a' } }]).length);
t('name via borrowed', ()=>({ f: MC }).f(Z, { toString(){ return 'a' } }).length);
t('name via borrowed throws', ()=>({ f: MC }).f(Z, { toString(){ throw new SyntaxError('s') } }));
t('name via by-name', ()=>WebAssembly.Module.customSections(Z, { toString(){ return 'a' } }).length);
t('name via by-name throws', ()=>WebAssembly.Module.customSections(Z, { toString(){ throw new URIError('u') } }));
t('name via by-name valueOf', ()=>WebAssembly.Module.customSections(Z, { valueOf(){ return 'a' } }).length);
t('name get trap', ()=>{ var p = new Proxy({}, { get(t, k){ if (k === Symbol.toPrimitive) return undefined; return function(){ return 'a' } } }); return MC(Z, p).length });
t('name via sub', ()=>{ class X extends WebAssembly.Module {} return X.customSections(Z, { toString(){ return 'a' } }).length });
t('name this irrelevant', ()=>{ var l = []; MC.call({ get x(){ l.push('this') } }, Z, 'a'); return l });
t('foreign results', ()=>{ var r = OM.imports(M), e = OM.exports(M), c = OM.customSections(Z, 'a'); return [r instanceof o.Array, r instanceof Array, Object.getPrototypeOf(r[0]) === o.Object.prototype, e instanceof o.Array, c instanceof o.Array, c[0] instanceof o.ArrayBuffer, c[0] instanceof ArrayBuffer] });
t('foreign module arg', ()=>{ var fm = new OM(mod(custom('a', [1]))); return [MI(fm).length, MC(fm, 'a').length, MC(fm, 'a')[0] instanceof ArrayBuffer, OM.customSections(fm, 'a')[0] instanceof o.ArrayBuffer] });
t('foreign errors', ()=>{ var r = []; try { OM.imports(1) } catch (e) { r.push(e instanceof o.TypeError, e instanceof TypeError) } try { MI.call(o, 1) } catch (e) { r.push(e instanceof o.TypeError, e instanceof TypeError) } try { OM.customSections(Z) } catch (e) { r.push(e instanceof o.TypeError, e instanceof TypeError) } try { OM.customSections(Z, Symbol()) } catch (e) { r.push(e instanceof o.TypeError, e instanceof TypeError) } return r });
t('foreign fn identity', ()=>[OM.imports === MI, OM.imports.name, Object.getPrototypeOf(OM.imports) === o.Function.prototype, Object.getPrototypeOf(MI) === Function.prototype]);
t('foreign borrowed', ()=>{ var f = OM.exports; return [f(M) instanceof o.Array, f.call(null, M).length] });
t('foreign hook', ()=>{ var l = []; var r = OM.customSections(Z, { toString(){ l.push(this === undefined); return 'a' } }); return [r.length, l.length, r instanceof o.Array] });
t('foreign hook throws', ()=>{ try { OM.customSections(Z, { toString(){ throw new Error('x') } }) } catch (e) { return [e instanceof Error, e.message] } });
t('foreign subclass', ()=>{ class X extends OM {} return [X.imports(M) instanceof o.Array, X.imports === OM.imports] });
t('foreign swap', ()=>{ var f = OM.imports; OM.imports = function(){ return 'o' }; var r = [OM.imports(M), o.WebAssembly.Module.imports(M)]; OM.imports = f; return r });
t('foreign gc', ()=>{ var held = []; for (var i = 0; i < 50; i++) held.push(OM.customSections(Z, 'a')); gc(); return held.map(h => rd(h[1])).length + ':' + rd(held[49][0]) });
t('many results', ()=>{ var h = []; for (var i = 0; i < 100; i++) h.push(MI(M), ME(M), MC(Z, 'a')); gc(); return [h.length, h[297][0].byteLength, h[0][0].module] });
t('many cs gc', ()=>{ var h = []; for (var i = 0; i < 200; i++) h.push(MC(Z, 'a')[0]); gc(); return [h.length, rd(h[199]), h[0] === h[1]] });
t('cs detach', ()=>{ var b = MC(Z, 'a')[0]; var c = b.transfer(); return [b.byteLength, c.byteLength, MC(Z, 'a')[0].byteLength] });
t('exports kinds', ()=>ME(R).map(d => d.kind + ':' + d.name).join());
t('imports kinds', ()=>MI(R).map(d => d.kind + ':' + d.module + '.' + d.name).join());
t('exports unicode', ()=>ME(E).map(d => d.name));
t('imports dup', ()=>MI(I));
t('imports from compiled', ()=>{ var m2 = new WebAssembly.Module(mod(typesec([[[],[]]]), sec(2, vec([imp('p','q',[0,0])])))); return MI(m2) });
t('toString of fn', ()=>[MI.toString(), ME.toString(), MC.toString()]);
t('fn proto', ()=>[Object.getPrototypeOf(MI) === Function.prototype, MI instanceof Function, MI.hasOwnProperty('prototype'), MI.hasOwnProperty('name')]);
t('fn props desc', ()=>[MI,ME,MC].map(f => ['name','length'].map(k => { var d = Object.getOwnPropertyDescriptor(f, k); return [d.writable, d.enumerable, d.configurable, d.value].join() }).join('|')));
t('fn props mutate', ()=>{ MI.name = 'zz'; MI.extra = 1; return [MI.name, MI.extra, MC.extra] });
t('statics on ctor', ()=>['imports','exports','customSections'].map(k => { var d = Object.getOwnPropertyDescriptor(WebAssembly.Module, k); return [d.writable, d.enumerable, d.configurable, typeof d.value].join() }));
t('statics own keys', ()=>Reflect.ownKeys(createGlobalObject().WebAssembly.Module).map(String).join());
t('statics own keys read', ()=>{ var F = createGlobalObject().WebAssembly.Module; F.exports; F.imports.name; F.customSections.length; return Reflect.ownKeys(F).map(String).join() });
t('in', ()=>['imports','exports','customSections','prototype','name','length'].map(k => k in WebAssembly.Module).join());
t('hasOwn', ()=>['imports','exports','customSections'].map(k => WebAssembly.Module.hasOwnProperty(k)).join());
t('for in', ()=>{ var r = []; for (var k in createGlobalObject().WebAssembly.Module) r.push(k); return r });
t('keys', ()=>Object.keys(createGlobalObject().WebAssembly.Module));
t('bind', ()=>MI.bind(null, M)().length);
t('bind cs', ()=>MC.bind(null, Z)('a').length);
t('call.call', ()=>Function.prototype.call.call(MI, null, M).length);
t('apply.call', ()=>Function.prototype.apply.call(MC, null, [Z, 'a']).length);
t('hook wasm call', ()=>{ var inst = new WebAssembly.Instance(new WebAssembly.Module(mod(typesec([[[],[I32]]]), sec(3, vec([[0]])), sec(7, vec([nm('f').concat([0,0])])), sec(10, vec([[4,0,0x41,7,0x0b]]))))); return MC(Z, { toString(){ return inst.exports.f() === 7 ? 'a' : 'b' } }).length });
t('hook instantiates', ()=>MC(Z, { toString(){ new WebAssembly.Module(mod(custom('q', [1]))); return 'a' } }).length);
t('hook frozen module list', ()=>{ var arr = []; MC(Z, { toString(){ arr.push(MI(M), ME(M)); return 'b' } }); return arr.length });
t('many hook calls', ()=>{ var n = 0; var h = { toString(){ n++; return 'a' } }; for (var i = 0; i < 300; i++) MC(Z, h); return n });
t('many imports', ()=>{ var n = 0; for (var i = 0; i < 300; i++) n += MI(M).length + ME(M).length; return n });
t('loop alias', ()=>{ var fs = [MI, ME]; var n = 0; for (var i = 0; i < 100; i++) n += fs[i % 2](R).length; return n });
t('loop gc', ()=>{ var keep = []; for (var i = 0; i < 100; i++) { keep.push(MC(Z, 'a')[0]); if (i % 25 == 0) gc() } return keep.map(b => b.byteLength).join() });
t('big section', ()=>{ var big = new WebAssembly.Module(mod(custom('big', new Array(5000).fill(7)))); var b = MC(big, 'big')[0]; return [b.byteLength, new Uint8Array(b)[4999]] });
t('sections many', ()=>{ var parts = []; for (var i = 0; i < 60; i++) parts.push(custom('s', [i])); var m = new WebAssembly.Module(mod.apply(null, parts)); var r = MC(m, 's'); return [r.length, new Uint8Array(r[59])[0]] });
t('name long', ()=>MC(Z, 'a'.repeat(5000)).length);
t('name hook returns long', ()=>MC(Z, { toString(){ return 'a'.repeat(2000) } }).length);
t('frozen ctor', ()=>{ var f = Object.freeze(WebAssembly.Module); try { WebAssembly.Module.imports = 1 } catch (e) {} return typeof WebAssembly.Module.imports });
t('accessor override set', ()=>{ var l = []; class X extends WebAssembly.Module { static get imports(){ l.push('g'); return function(){ return 'x' } } } return [X.imports(M), l] });
t('static super customSections hook', ()=>{ var l = []; class X extends WebAssembly.Module { static customSections(m, n){ l.push('pre'); var r = super.customSections(m, n); l.push('post'); return r.length } } return [X.customSections(Z, { toString(){ l.push('hook'); return 'a' } }), l] });
t('Reflect.get fn', ()=>[Reflect.get(WebAssembly.Module, 'imports') === MI, Reflect.has(WebAssembly.Module, 'exports')]);
t('Reflect.apply bad args', ()=>Reflect.apply(MC, null, []));
t('Reflect.apply bad list', ()=>Reflect.apply(MI, null, 5));
t('Reflect.construct', ()=>Reflect.construct(MI, [M]));
t('function toString', ()=>Function.prototype.toString.call(MC));
t('name property tostring', ()=>MC + '');
t('typeof results', ()=>[typeof MI(M), typeof MC(Z,'a'), MC(Z,'a').constructor === Array, MC(Z,'a')[0].constructor === ArrayBuffer]);
t('instanceof', ()=>[MI(M) instanceof Array, MC(Z, 'a')[0] instanceof ArrayBuffer, ME(M)[0] instanceof Object]);
t('JSON', ()=>[JSON.stringify(MI(M)[0]), JSON.stringify(MC(Z, 'a'))]);
t('descriptor mutate shared', ()=>{ var a = ME(M); a[0].name = 'zz'; return [ME(M)[0].name, Object.isFrozen(a), Object.isExtensible(a[0])] });
t('imports equal each time', ()=>JSON.stringify(MI(M)) === JSON.stringify(MI(M)));
t('exports gc', ()=>{ var a = ME(R); gc(); gc(); return a.length + ':' + a[3].name });
t('deep hook', ()=>{ var depth = 0; function mk(n){ return { toString(){ depth++; if (n > 0) MC(Z, mk(n - 1)); return 'a' } } } MC(Z, mk(15)); return depth });
