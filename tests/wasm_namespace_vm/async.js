// Programs for the WebAssembly namespace and constructor differential tests. The part before the
// marker defines the helpers and the smallest modules; every test after it is independent and
// prints what the pinned native shell prints. tests/wasm_namespace_vm.rs compares this engine
// with the recorded output (the .golden file next to it) and, ignored, with the live native shell.
var B = new Uint8Array([0,97,115,109,1,0,0,0]);
var SEVEN = new Uint8Array([0,97,115,109,1,0,0,0,1,5,1,96,0,1,127,3,2,1,0,7,9,1,5,115,101,118,101,110,0,0,10,6,1,4,0,65,7,11]);
function t(l,f){try{print(l,'=>',''+f());}catch(e){print(l,'!!',e.name+': '+e.message);}}
function E(){return new WebAssembly.Instance(new WebAssembly.Module(SEVEN)).exports}
// ---- tests ----
t('compile val', function(){ var c = WebAssembly.compile; var p = c(B); p.then(function(m){ print('c1', m instanceof WebAssembly.Module) }); return p instanceof Promise });
t('compile call', function(){ var p = WebAssembly.compile.call(null, B); p.then(function(m){ print('c2', m instanceof WebAssembly.Module) }); return 1 });
t('compile apply', function(){ var p = WebAssembly.compile.apply(null, [B]); p.then(function(m){ print('c3', m instanceof WebAssembly.Module) }); return 1 });
t('compile spread', function(){ var p = WebAssembly.compile(...[B]); p.then(function(m){ print('c4', m instanceof WebAssembly.Module) }); return 1 });
t('compile reflect', function(){ var p = Reflect.apply(WebAssembly.compile, null, [B]); p.then(function(m){ print('c5', m instanceof WebAssembly.Module) }); return 1 });
t('compile bad', function(){ var p = WebAssembly.compile.call(null, 1); p.catch(function(e){ print('c6', e.name, e.message) }); return 1 });
t('instantiate val', function(){ var i = WebAssembly.instantiate; i(B).then(function(r){ print('i1', Object.keys(r).join(), r.instance instanceof WebAssembly.Instance, r.module instanceof WebAssembly.Module) }); return 1 });
t('instantiate module', function(){ var m = new WebAssembly.Module(B); WebAssembly.instantiate.call(null, m).then(function(r){ print('i2', r instanceof WebAssembly.Instance) }); return 1 });
t('instantiate apply', function(){ WebAssembly.instantiate.apply(null, [B, {}]).then(function(r){ print('i3', Object.keys(r).join()) }); return 1 });
t('promise tick', function(){ var order=[]; WebAssembly.compile.call(null,B).then(function(){ order.push('a'); }); Promise.resolve().then(function(){ order.push('p') }); WebAssembly.compile(B).then(function(){ order.push('b'); print(order.join()) }); return 1 });
t('cross compile async', function(){ var o = createGlobalObject(); var p = o.WebAssembly.compile(B); p.then(function(m){ print('x1', m instanceof o.WebAssembly.Module, m instanceof WebAssembly.Module, Object.getPrototypeOf(m)===o.WebAssembly.Module.prototype) }); return 1 });
t('cross instantiate async', function(){ var o = createGlobalObject(); var p = o.WebAssembly.instantiate(B); p.then(function(r){ print('x2', r.instance instanceof o.WebAssembly.Instance, r.instance instanceof WebAssembly.Instance, r.constructor===o.Object, Object.getPrototypeOf(r)===o.Object.prototype) }); return 1 });
t('cross reject', function(){ var o = createGlobalObject(); o.WebAssembly.instantiate(1).catch(function(e){ print('x3', e instanceof o.TypeError, e instanceof TypeError) }); return 1 });
t('cross compile reject', function(){ var o = createGlobalObject(); o.WebAssembly.compile(new Uint8Array(4)).catch(function(e){ print('x4', e instanceof o.WebAssembly.CompileError, e instanceof WebAssembly.CompileError, e.constructor===o.WebAssembly.CompileError) }); return 1 });
