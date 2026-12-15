// SPDX-License-Identifier: BSD-3-Clause
//! What the Rust side of the instances of a script keeps alive, which a script
//! cannot see.

use std::cell::Cell;

use crate::compiler::compile;

thread_local! {
    /// The `InstanceData`s alive on this thread.
    pub(super) static LIVE_INSTANCES: Cell<usize> = const { Cell::new(0) };
    /// The handles of plain import values that requests of `instantiate` keep
    /// in use until they finish, on this thread.
    pub(super) static PINNED: Cell<usize> = const { Cell::new(0) };
}

/// An owner whose table can hold the functions of other instances, and a
/// provider and a caller back into the owner, as a script would build them.
const MODULES: &str = r#"
function leb(n){var o=[];do{var b=n&127;n>>>=7;if(n)b|=128;o.push(b)}while(n);return o}
function nm(s){var o=[];for(var i=0;i<s.length;i++)o.push(s.charCodeAt(i));return leb(o.length).concat(o)}
function sec(id,b){return [id].concat(leb(b.length),b)}
function vec(items){var o=leb(items.length);items.forEach(function(x){o=o.concat(x)});return o}
function mod(){var o=[0,97,115,109,1,0,0,0];for(var i=0;i<arguments.length;i++)o=o.concat(arguments[i]);return new Uint8Array(o)}
function body(code){var b=[0].concat(code,[0x0b]);return leb(b.length).concat(b)}
var TY=sec(1,vec([[0x60,1,0x7f,1,0x7f],[0x60,2,0x7f,0x7f,1,0x7f]]));
// owner: double(x), call1(i, x) through its table of 4 (memory of 8 pages so it is not small)
var OWNER=mod(TY,sec(3,vec([[0],[1]])),sec(4,vec([[0x70,0,4]])),sec(5,vec([[0,8]])),
  sec(7,vec([nm('double').concat([0,0]),nm('call1').concat([0,1]),nm('tab').concat([1,0])])),
  sec(10,vec([body([0x20,0,0x41,2,0x6c]),body([0x20,1,0x20,0,0x11,0,0])])));
// caller: imports env.back, exports g(x) = back(x) + 1
var CALLER=mod(TY,sec(2,vec([nm('env').concat(nm('back'),[0,0])])),sec(3,vec([[0]])),
  sec(7,vec([nm('g').concat([0,1])])),sec(10,vec([body([0x20,0,0x10,0,0x41,1,0x6a])])));
function pair(){
  var o=new WebAssembly.Instance(new WebAssembly.Module(OWNER)).exports;
  var c=new WebAssembly.Instance(new WebAssembly.Module(CALLER),{env:{back:o.double}}).exports;
  o.tab.set(1,c.g);
  return o.call1(1,2);
}
"#;

fn run(body: &str) -> String {
    run_source(&format!("{MODULES}{body}"))
}

fn run_source(source: &str) -> String {
    let mut out = Vec::new();
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(100_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out.join("\n")
}

/// Instances that hold each other, an owner through a function of the other in
/// its table and the other through an import of the owner, are one cycle of
/// native references. None of them is alive once the script is over.
#[test]
fn instances_that_hold_each_other_through_tables_are_freed() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let printed = run("var n = 0; for (var i = 0; i < 6; i++) n += pair(); print(n)");
    assert_eq!(printed, "30");
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}

/// And while the script runs, once nothing refers to them and a collection
/// happens, which is where the reservations of instances are given back.
#[test]
fn such_instances_are_freed_when_the_script_lets_go_of_them() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let printed = run(
        "for (var i = 0; i < 6; i++) pair();
         for (var i = 0; i < 20; i++) new WebAssembly.Table({ element: 'externref', initial: 1000000 });
         print('done')",
    );
    assert_eq!(printed, "done");
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}

/// The same pair made by promises, the owner from bytes and the caller from a
/// module that is linked to the owner's function in the call: the instances
/// are as freed as when they are made at once.
#[test]
fn instances_made_by_promises_are_freed() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let printed = run(
        "function pairAsync() {
           return WebAssembly.instantiate(OWNER).then(function (r) {
             var o = r.instance.exports;
             return WebAssembly.instantiate(new WebAssembly.Module(CALLER), { env: { back: o.double } }).then(function (c) {
               o.tab.set(1, c.exports.g);
               return o.call1(1, 2);
             });
           });
         }
         var n = 0, p = Promise.resolve();
         for (var i = 0; i < 6; i++) p = p.then(pairAsync).then(function (v) { n += v });
         p.then(function () { print(n) })",
    );
    assert_eq!(printed, "30");
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}

/// An instance with a mutable `funcref` global and a function, as a script
/// would build them (with the helpers of `MODULES`), and a module that imports
/// `externref` globals.
const REFERENCES: &str = r#"
var HOLDER=mod(sec(1,vec([[0x60,0,1,0x7f]])),sec(3,vec([[0]])),sec(6,vec([[0x70,1,0xd0,0x70,0x0b]])),
  sec(7,vec([nm('g').concat([3,0]),nm('f').concat([0,0])])),sec(10,vec([body([0x41,1])])));
var TAKER=mod(sec(2,vec([nm('e').concat(nm('x'),[3,0x6f,0]),nm('e').concat(nm('m'),[3,0x6f,1])])),
  sec(7,vec([nm('x').concat([3,0])])));
function holder(){return new WebAssembly.Instance(new WebAssembly.Module(HOLDER)).exports}
function cycle(){var a=holder(),b=holder();a.g.value=b.f;b.g.value=a.f;return a.g.value()+b.g.value()}
"#;

fn run_references(body: &str) -> String {
    run(&format!("{REFERENCES}{body}"))
}

/// Two instances whose `funcref` globals hold the other's function hold each
/// other, as instances do through tables, and are freed as they are.
#[test]
fn instances_that_hold_each_other_through_funcref_globals_are_freed() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let printed = run_references("var n = 0; for (var i = 0; i < 6; i++) n += cycle(); print(n)");
    assert_eq!(printed, "12");
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}

#[test]
fn such_instances_are_freed_when_the_script_lets_go_of_them_too() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let printed = run_references(
        "for (var i = 0; i < 6; i++) cycle();
         for (var i = 0; i < 20; i++) new WebAssembly.Table({ element: 'externref', initial: 1000000 });
         print('done')",
    );
    assert_eq!(printed, "done");
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}

/// A request to instantiate a module that was linked in the call pins the handles it made for
/// plain import values until it finishes, and lets go of them however it ends: finished or failed.
#[test]
fn requests_let_go_of_the_handles_they_pinned() {
    let before = PINNED.with(Cell::get);
    let printed = run_references(
        "var taker = new WebAssembly.Module(TAKER), shared = new WebAssembly.Global({ value: 'externref', mutable: true });
         var done = 0;
         WebAssembly.instantiate(taker, { e: { x: 'finished', m: shared } }).then(function () { done++ });
         WebAssembly.instantiate(taker, { e: { x: 'also', m: shared } }).then(function () { done++ });
         // The link fails after a plain reference was pinned.
         WebAssembly.instantiate(taker, { e: { x: 'failed', m: 1 } }).then(function () {}, function () { done++ });
         Promise.resolve().then(function () {}).then(function () {}).then(function () { print(done) });
         // Requests no one waits for, which finish after the script's microtasks.
         for (var i = 0; i < 20; i++) WebAssembly.instantiate(taker, { e: { x: 'pending' + i, m: shared } });",
    );
    // Only the failed link has settled by the time the microtasks run.
    assert_eq!(printed, "1");
    assert_eq!(PINNED.with(Cell::get), before);
}

/// Past the bound on pending requests the call is rejected, with what it pinned given back.
#[test]
fn a_request_refused_for_the_bound_lets_go_of_what_it_pinned() {
    let before = PINNED.with(Cell::get);
    let source = format!(
        "{MODULES}{REFERENCES}
         var taker = new WebAssembly.Module(TAKER), shared = new WebAssembly.Global({{ value: 'externref', mutable: true }});
         for (var i = 0; i < 4200; i++) WebAssembly.instantiate(taker, {{ e: {{ x: 'pending' + i, m: shared }} }}).then(null, function (e) {{ print(e.name) }});"
    );
    let mut rejected = 0;
    let result = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(100_000_000, |_| rejected += 1);
    // The request is rejected with a `RangeError`, as an asynchronous call's failures are.
    assert!(result.is_ok(), "{result:?}");
    assert!(rejected > 0);
    assert_eq!(PINNED.with(Cell::get), before);
}

#[test]
fn reentry_releases_frames_after_the_host_depth_limit() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let out=run("
        var count=0;
        var q=new WebAssembly.Instance(new WebAssembly.Module(CALLER),{env:{back:function(x){count++;return x?q.g(x-1):4}}}).exports;
        try{q.g(40)}catch(e){print(e.name,count)}
        print(q.g(0),count)");
    let depth = crate::wasm_exec::MAX_HOST_DEPTH;
    assert_eq!(out, format!("RangeError {depth}\n5 {}", depth + 1));
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}

#[test]
fn interruption_in_a_getter_releases_earlier_externrefs() {
    let before = PINNED.with(Cell::get);
    let source=format!("{MODULES}{REFERENCES}
        var taker=new WebAssembly.Module(TAKER);
        new WebAssembly.Instance(taker,{{e:{{x:{{}},get m(){{print('entered');for(var j=0;j<10000;j++){{}}}}}}}});");
    let mut observed = false;
    let result = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(30000, |_| {
            observed = true;
            assert_eq!(PINNED.with(Cell::get), before + 1);
        });
    assert!(observed);
    assert!(matches!(
        result,
        Err(crate::interpreter::Error::BudgetExceeded(_))
    ));
    assert_eq!(PINNED.with(Cell::get), before);
}

#[test]
fn a_cancelled_callback_releases_the_suspended_operand_and_instance() {
    let before = PINNED.with(Cell::get);
    let live = LIVE_INSTANCES.with(Cell::get);
    let source=format!("{MODULES}
        var b=mod(sec(1,[2,96,0,0,96,0,1,111]),
          sec(2,vec([nm('e').concat(nm('f'),[0,0]),nm('e').concat(nm('g'),[3,111,1])])),
          sec(3,[1,1]),sec(7,vec([nm('x').concat([0,1])])),sec(10,vec([body([35,0,16,0])])));
        var g=new WebAssembly.Global({{value:'externref',mutable:true}},{{}});
        var q=new WebAssembly.Instance(new WebAssembly.Module(b),{{e:{{g:g,f:function(){{g.value=null;gc();print(1);for(var j=0;j<10000;j++){{}}}}}}}}).exports;
        q.x();");
    let mut observed = false;
    let result = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(30000, |_| {
            observed = true;
            assert_eq!(PINNED.with(Cell::get), before + 1);
        });
    assert!(observed);
    assert!(matches!(
        result,
        Err(crate::interpreter::Error::BudgetExceeded(_))
    ));
    assert_eq!(PINNED.with(Cell::get), before);
    assert_eq!(LIVE_INSTANCES.with(Cell::get), live);
}

// Load identical binary fixtures through the JS WebAssembly API in both shells.
fn fixture_script(loader: &str, body: &str) -> String {
    let helpers = include_str!("../../../../tests/wasm_function_import_vm/corpus.js")
        .split_once("\nt('")
        .expect("corpus prelude")
        .0;
    format!("{helpers}\n{loader}\n{body}")
}

fn validated_fixture(body: &str, expected: &str) {
    let source = fixture_script(
        "function loadFixture(f,op,i){return inst(f(op),i).exports}",
        body,
    );
    assert_eq!(run_source(&source), expected);
}

fn drive_real_fixture(
    body: &str,
    mut observe: impl FnMut(String) -> Result<(), crate::interpreter::Error>,
) -> Result<(), crate::interpreter::Error> {
    let source = fixture_script(
        "function loadFixture(f,op,i){return inst(f(op),i).exports}",
        body,
    );
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output_result(2_000_000, |args| {
            observe(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })?;
    Ok(())
}

fn native_fixture(body: &str, expected: &str) {
    let source = fixture_script(
        "function loadFixture(f,op,i){return inst(f(op),i).exports}",
        body,
    );
    let result = std::process::Command::new(std::env::var_os("NATIVE_JSC").unwrap())
        .args(["-e", &source])
        .output()
        .unwrap();
    assert!(result.status.success(), "{:?}", result);
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim_end(),
        expected
    );
}

const EXCEPTION_REFS: &str = r#"function fixture(op){
 return mod(typesec([[[],[]]]),sec(2,vec([imp('env','f',[0,0]),imp('env','collect',[0,0])])),funcs([0]),sec(13,[1,0,0]),exports([exp('x',0,2),exp('tag',4,0)]),code([body(op)]))
}
function run(op,k){
 var n=0, o, q=loadFixture(fixture,op,{env:{f:function(){throw o},collect:function(){n++;gc()}}});
 o=k===1?null:k===2?new WebAssembly.Exception(q.tag,[]):{};
 try{q.x();print('miss')}catch(e){print(n,e===o,e===o?'same':e.name+' '+e.message.split(' (evaluating')[0])}
}
var all=[2,105,31,64,1,3,0,16,0,11,15,11,16,1,10];
run(all,0);run(all,1);
run([2,105,31,64,1,1,0,0,16,0,11,15,11,16,1,10],2);
run([208,105,10],0);
run([2,105,31,64,1,3,0].concat(all,[11,15,11,16,1,10]),0);"#;
const EXCEPTION_RESULT: &str = "1 true same\n1 true same\n1 true same\n0 false RuntimeError throw_ref on a null reference\n2 true same";

#[test]
fn exception_references_survive_resumption() {
    validated_fixture(EXCEPTION_REFS, EXCEPTION_RESULT);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_exception_references_survive_resumption() {
    native_fixture(EXCEPTION_REFS, EXCEPTION_RESULT);
}

const TAIL_REFS: &str = r#"function fixture(op){
 return mod(typesec([[[I32],[I32]]]),sec(2,vec([imp('env','f',[0,0]),imp('env','t',[1,FUN,0,1])])),funcs([0]),exports([exp('x',0,1)]),sec(9,vec([[3,0,1,0]])),code([body(op)]))
}
var tb=new WebAssembly.Table({element:'anyfunc',initial:1}),n=0;
function run(op){
 var q=loadFixture(fixture,op,{env:{f:function(x){n++;gc();return x+2},t:tb}});
 try{print(q.x(5),n)}catch(e){print(e.name,e.message.split(' (evaluating')[0],n)}
}
run([32,0,210,0,20,0,65,1,106]);
run([32,0,210,0,21,0]);
run([32,0,208,0,21,0]);
var ind=[32,0,65,0,19,0,0];
run(ind);run([32,0,65,1,19,0,0]);
tb.set(0,p().seven);run(ind);
tb.set(0,p().neg);run(ind);
tb.set(0,c(CNEG,function(x){n++;gc();return x+11}).re);run(ind);
function local(op){return mod(typesec([[[I32],[I32]]]),funcs([0]),tabs([[FUN,1]]),exports([exp('x',0,0),exp('t',1,0)]),sec(9,vec([[0,65,0,11,1,0]])),code([body(op)]))}
var dec=[32,0,69,4,64,65,7,15,11,32,0,65,1,107];
print(loadFixture(local,dec.concat([210,0,21,0])).x(17));
var q=loadFixture(local,dec.concat([65,0,19,0,0]));
print(q.x(17));q.t.set(0,p().neg);print(q.x(6));"#;
const TAIL_RESULT: &str = "8 1
7 2
RuntimeError call_ref to a null reference 2
RuntimeError call_indirect to a signature that does not match 2
RuntimeError Out of bounds call_indirect 2
RuntimeError call_indirect to a signature that does not match 2
-5 2
16 3
7
7
-5";

#[test]
fn tail_references_resolve_live_targets() {
    validated_fixture(TAIL_REFS, TAIL_RESULT);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_tail_references_resolve_live_targets() {
    native_fixture(TAIL_REFS, TAIL_RESULT);
}

const SAVED_EXCEPTION_REFERENCES: &str = r#"function tagged(op){
 return mod(typesec([[[],[]],[[111],[]],[[],[111]]]),
 sec(2,vec([imp('env','f',[0,0]),imp('env','collect',[0,0])])),funcs([2]),sec(13,[1,0,1]),exports([exp('x',0,2),exp('tag',4,0)]),code([body(op,[1,1,105])]))
}
var count=0,obj={n:41},q;
function load(op){return loadFixture(tagged,op,{env:{
 f:function(){throw new WebAssembly.Exception(q.tag,[obj])},
 collect:function(){count++;gc()}
}})}
var save=[2,105,31,64,1,3,0,16,0,11,0,11,33,0,16,1,32,0,10];
q=load(save);try{q.x()}catch(e){print(e.is(q.tag),e.getArg(q.tag,0)===obj,count)}
q=load([2,111,31,64,1,0,0,0].concat(save,[11,0,11]));print(q.x()===obj,count);
q=load([2,105,31,64,1,3,0,208,105,10,11,0,11,26,208,111]);
try{q.x()}catch(e){print(e.name,e.message.split(' (evaluating')[0],count)}"#;
const SAVED_EXCEPTION_REFERENCES_RESULT: &str = "true true 1
true 2
RuntimeError throw_ref on a null reference 2";

#[test]
fn saved_exception_references() {
    validated_fixture(
        SAVED_EXCEPTION_REFERENCES,
        SAVED_EXCEPTION_REFERENCES_RESULT,
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_saved_exception_references() {
    native_fixture(
        SAVED_EXCEPTION_REFERENCES,
        SAVED_EXCEPTION_REFERENCES_RESULT,
    );
}

#[test]
fn cancelled_exception_references_release_vm_roots() {
    use crate::interpreter::Error;
    let live = LIVE_INSTANCES.with(Cell::get);
    let pins = PINNED.with(Cell::get);
    let script = r#"function make(op){
        return mod(typesec([[[],[]]]),sec(2,vec([imp('e','f',[0,0]),imp('e','g',[0,0])])),
            funcs([0]),exports([exp('x',0,2)]),code([body(op)]))
    }
    loadFixture(make,[2,105,31,64,1,3,0,16,0,11,15,11,16,1,10],{e:{
        f:function(){throw {n:17}},g:function(){gc();print('cancel')}
    }}).x()"#;
    let mut observed = false;
    let result = drive_real_fixture(script, |line| {
        assert_eq!(line, "cancel");
        assert_eq!(PINNED.with(Cell::get), pins + 1);
        observed = true;
        Err(Error::BudgetExceeded(0))
    });
    assert!(observed);
    assert!(matches!(result, Err(Error::BudgetExceeded(_))));
    assert_eq!(PINNED.with(Cell::get), pins);
    assert_eq!(LIVE_INSTANCES.with(Cell::get), live);
}

const TYPED_TABLE_TARGETS: &str = r#"function fixture(op){
 return mod(typesec([[[I32],[I32]],[[I32],[I32]]]),sec(2,vec([imp('e','t',[1,FUN,0,1])])),funcs([0]),exports([exp('x',0,0)]),code([body(op)]))
}
var tb=new WebAssembly.Table({element:'anyfunc',initial:1});
function make(op){return loadFixture(fixture,op,{e:{t:tb}}).x}
var test=make([65,0,37,0,251,20,1]),cast=make([32,0,65,0,37,0,251,22,1,21,0]),nullable=make([32,0,65,0,37,0,251,23,1,212,20,1]);
function run(x){try{return x(6)}catch(e){return e.message.split(' (evaluating')[0]}}
function visit(v){tb.set(0,v);gc();print(test(0),run(cast),run(nullable))}
visit(null);visit(p().seven);visit(p().neg);visit(c(CNEG,function(x){gc();return x+1}).re);visit(null);
var bnull=make([2,64,65,0,37,0,213,0,26,65,1,15,11,65,0]);
var bnonnull=make([2,100,FUN,65,0,37,0,214,0,65,0,15,11,26,65,1]);
print(bnull(0),bnonnull(0));tb.set(0,p().neg);print(bnull(0),bnonnull(0));"#;
const TYPED_TABLE_TARGETS_RESULT:&str="0 access to a null reference ref.as_non_null to a null reference
0 ref.cast failed to cast reference to target heap type ref.cast failed to cast reference to target heap type
1 -6 -6
1 7 7
0 access to a null reference ref.as_non_null to a null reference
0 0
1 1";

#[test]
fn typed_table_targets() {
    validated_fixture(TYPED_TABLE_TARGETS, TYPED_TABLE_TARGETS_RESULT);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_typed_table_targets() {
    native_fixture(TYPED_TABLE_TARGETS, TYPED_TABLE_TARGETS_RESULT);
}

const EXCEPTION_PAYLOAD_CONTRACT: &str = r#"function payload(op){return mod(typesec([[[],[]],[[111],[]],[[],[111]],[[],[111,105]]]),sec(2,vec([imp('e','f',[0,0])])),funcs([2]),sec(13,[1,0,1]),exports([exp('x',0,1),exp('tag',4,0)]),code([body(op)]))}
var key={},w=inst(payload([2,3,31,64,1,1,0,0,16,0,11,0,11,26]),{e:{f:function(){throw new WebAssembly.Exception(w.tag,[key])}}}).exports;print(w.x()===key);
print(WebAssembly.validate(payload([208,111,10])),WebAssembly.validate(payload([2,111,31,64,1,3,0,0,11,0,11])));"#;
const EXCEPTION_PAYLOAD_CONTRACT_RESULT: &str = "true
false false";

#[test]
fn exception_payload_contract() {
    validated_fixture(
        EXCEPTION_PAYLOAD_CONTRACT,
        EXCEPTION_PAYLOAD_CONTRACT_RESULT,
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_exception_payload_contract() {
    native_fixture(
        EXCEPTION_PAYLOAD_CONTRACT,
        EXCEPTION_PAYLOAD_CONTRACT_RESULT,
    );
}

const PRECISE_FUNCTION_CONTRACTS: &str = r#"function T(ts){return sec(1,vec(ts.map(function(t){return [96].concat(vec(t[0]),vec(t[1]))})))}
var neg=[[[I32]],[[I32]]],nul=[99,0],nn=[100,0],f=p().neg,wrong=p().seven;
function show(q){try{print(q())}catch(e){print(e.name,e.message.split(' (evaluating')[0])}}
function cons(ty){return mod(T([neg,[[ty],[[I32]]]]),funcs([1]),exports([exp('x',0,0)]),code([body([65,7,32,0,21,0])]))}
var a=inst(cons(nul)).exports.x,b=inst(cons(nn)).exports.x;
show(()=>a(f));show(()=>a(null));show(()=>b(null));show(()=>b(wrong));show(()=>b(function(){}));
function ret(ty){return mod(T([neg,[[],[ty]],[[],[[I32]]]]),sec(2,vec([imp('env','f',[0,1])])),funcs([2]),exports([exp('x',0,1)]),code([body([65,8,16,0,20,0])]))}
function runRet(v){show(()=>c(ret(nn),function(){gc();return v}).x())}
runRet(f);runRet(null);runRet(wrong);
var ext=inst(mod(T([[[[100,111]],[[100,111]]]]),funcs([0]),exports([exp('x',0,0)]),code([body([32,0])]))).exports.x;
show(()=>ext(null));show(()=>ext(9));
function link(ty,fn){
 var q=mod(T([[[],[]],neg,[[ty],[[I32]]]]),sec(2,vec([imp('env','f',[0,2]),imp('env','g',[0,0])])),exports([exp('re',0,0)]));
 var n=0;show(function(){var x=inst(q,{env:{f:fn,get g(){n++;return function(){}}}}).exports.re;return [x===fn,x(f)].join(',')});print(n)
}
link([99,1],a);link([100,1],a);link([99,0],a);
var r=mod(T([neg,[[nul],[[I32]]]]),sec(2,vec([imp('env','f',[0,1])])),exports([exp('re',0,0)]));
var wr=c(r,function(v){return v(6)}).re;link([99,1],wr);"#;
const PRECISE_FUNCTION_CONTRACTS_RESULT:&str="-7
RuntimeError call_ref to a null reference
TypeError Argument value did not match the reference type
TypeError Argument value did not match the reference type
TypeError Argument value did not match the reference type
-8
TypeError Host function incorrectly returned null for a nonnullable reference type
TypeError Argument value did not match the reference type
TypeError Non-null Externref cannot be null
9
true,-7
1
LinkError imported function env:f signature doesn't match the provided WebAssembly function's signature
0
LinkError imported function env:f signature doesn't match the provided WebAssembly function's signature
0
false,-6
1";

#[test]
fn precise_function_contracts() {
    validated_fixture(
        PRECISE_FUNCTION_CONTRACTS,
        PRECISE_FUNCTION_CONTRACTS_RESULT,
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_precise_function_contracts() {
    native_fixture(
        PRECISE_FUNCTION_CONTRACTS,
        PRECISE_FUNCTION_CONTRACTS_RESULT,
    );
}

const PRECISE_TABLE_CONTRACTS: &str = r#"function T(ts){return sec(1,vec(ts.map(function(t){return [96].concat(vec(t[0]),vec(t[1]))})))}
var neg=[[[I32]],[[I32]]],nul=[99,0],nn=[100,0],f=p().neg,wrong=p().seven;
function show(q){try{print(q())}catch(e){print(e.name,e.message.split(' (evaluating')[0])}}

var owner=mod(T([neg]),funcs([0]),sec(4,[1,99,0,0,1]),exports([exp('t',1,0),exp('x',0,0)]),sec(9,vec([[6,0,65,0,11,99,0,1,210,0,11]])),code([body([32,0])]));
var q=inst(owner).exports,tb=q.t;
function reader(ty){
 return mod(T([[[],[]],neg]),sec(2,vec([imp('e','t',[1].concat(ty,[0,1]))])),funcs([1]),exports([exp('t',1,0),exp('x',0,0)]),code([body(ty.length===2&&ty[1]===1?[32,0,65,0,37,0,21,1]:[32,0])]))
}
function link(ty,t){return inst(reader(ty),{e:{t:t}}).exports}
var r=link([99,1],tb);print(tb.get(0)===q.x,tb===r.t,r.x(4));
show(()=>tb.set(0,wrong));show(()=>tb.grow(1,wrong));print(tb.length,tb.get(0)===q.x);
show(()=>link([99,0],tb));show(()=>link([112],tb));show(()=>link([99,1],p().tab));show(()=>link([100,1],tb));
tb.set(0,f);gc();print(r.x(4),tb.get(0)===f);tb.set(0,null);show(()=>r.x(4));print(tb.grow(1,f),tb.get(1)===f);
var seen=0,bad=mod(T([neg,[[],[]]]),sec(2,vec([imp('e','t',[1,99,0,0,3]),imp('e','g',[0,1])])));
show(()=>inst(bad,{e:{t:p().tab,get g(){seen++}}}));print(seen);
var set=mod(T([neg,[[[99,0]],[]]]),sec(2,vec([imp('e','t',[1,99,0,0,1])])),funcs([1]),exports([exp('set',0,0)]),code([body([65,0,32,0,38,0])]));
var s=inst(set,{e:{t:tb}}).exports;s.set(q.x);show(()=>s.set(wrong));print(r.x(7),tb.get(0)===q.x);
var invalid=mod(T([neg,[[[112]],[]]]),funcs([1]),sec(4,[1,99,0,0,1]),code([body([65,0,32,0,38,0])]));
print(WebAssembly.validate(invalid))
var init=mod(T([neg]),funcs([0]),sec(4,[1,99,0,0,2]),exports([exp('t',1,0),exp('x',0,0)]),sec(9,vec([[6,0,65,0,11,99,0,2,208,0,11,210,0,11]])),code([body([32,0])]));
var a=inst(init).exports;print(a.t.get(0)===null,a.t.get(1)===a.x);
var wrap=c(CNEG,function(x){gc();return x+17}).re;
tb.set(0,wrap);print(tb.get(0)===wrap,r.x(4));
var imported=mod(T([neg]),sec(2,vec([imp('e','f',[0,0]),imp('e','t',[1,99,0,0,1])])),exports([exp('re',0,0)]),sec(9,vec([[6,0,65,0,11,99,0,1,210,0,11]])));
var w=inst(imported,{e:{t:tb,f:function(x){return x+11}}}).exports;gc();print(tb.get(0)===w.re,r.x(4));"#;
const PRECISE_TABLE_CONTRACTS_RESULT: &str = "true true 4
TypeError Argument value did not match the reference type
TypeError Argument value did not match the reference type
1 true
LinkError Table import e:t provided a 'type' that is wrong
LinkError Table import e:t provided a 'type' that is wrong
LinkError Table import e:t provided a 'type' that is wrong
LinkError Table import e:t provided a 'type' that is wrong
-4 true
RuntimeError call_ref to a null reference
1 true
LinkError Table import e:t provided a 'type' that is wrong
0
TypeError Argument value did not match the reference type
7 true
false
true true
true 21
true 15";

#[test]
fn precise_table_contracts() {
    validated_fixture(PRECISE_TABLE_CONTRACTS, PRECISE_TABLE_CONTRACTS_RESULT);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_precise_table_contracts() {
    native_fixture(PRECISE_TABLE_CONTRACTS, PRECISE_TABLE_CONTRACTS_RESULT);
}

const NONNULLABLE_TABLE_CONTRACTS: &str = r#"function T(ts){return sec(1,vec(ts.map(function(t){return [96].concat(vec(t[0]),vec(t[1]))})))}
var neg=[[[I32]],[[I32]]],nul=[99,0],nn=[100,0],f=p().neg,wrong=p().seven;
function show(q){try{print(q())}catch(e){print(e.name,e.message.split(' (evaluating')[0])}}

function nonnull(init){return mod(T([neg]),funcs([0]),sec(4,[1,64,0,100,0,0,2].concat(init,[11])),exports([exp('t',1,0),exp('x',0,0)]),code([body([32,0])]))}
var z=inst(nonnull([210,0])).exports,tb=z.t;
print(tb.get(1)===z.x,WebAssembly.validate(nonnull([208,0])));
show(()=>tb.set(0,null));show(()=>tb.set(0));show(()=>tb.grow(1,null));show(()=>tb.grow(1));show(()=>tb.grow(0,null));
print(tb.get(0)===z.x,tb.length);show(()=>tb.grow(1,f));
function consume(ty){return inst(mod(T([[[],[]],neg]),sec(2,vec([imp('e','t',[1,ty,1,0,1])])),funcs([1]),exports([exp('x',0,0)]),code([body([32,0,65,0,37,0,20,1])])),{e:{t:tb}}).exports.x(5)}
show(()=>consume(99));show(()=>consume(100));"#;
const NONNULLABLE_TABLE_CONTRACTS_RESULT:&str="true false
TypeError Argument value did not match the reference type
TypeError WebAssembly.Table.prototype.set requires the second argument for non-defaultable table type
TypeError Argument value did not match the reference type
TypeError WebAssembly.Table.prototype.grow requires the second argument for non-defaultable table type
TypeError Argument value did not match the reference type
true 2
2
LinkError Table import e:t provided a 'type' that is wrong
5";

#[test]
fn nonnullable_table_contracts() {
    validated_fixture(
        NONNULLABLE_TABLE_CONTRACTS,
        NONNULLABLE_TABLE_CONTRACTS_RESULT,
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_nonnullable_table_contracts() {
    native_fixture(
        NONNULLABLE_TABLE_CONTRACTS,
        NONNULLABLE_TABLE_CONTRACTS_RESULT,
    );
}

const INTERNAL_EXCEPTION_SIGNATURES: &str = r#"function T(ts){return sec(1,vec(ts.map(function(t){return [96].concat(vec(t[0]),vec(t[1]))})))}
var neg=[[[I32]],[[I32]]],nul=[99,0],nn=[100,0],f=p().neg,wrong=p().seven;
function show(q){try{print(q())}catch(e){print(e.name,e.message.split(' (evaluating')[0])}}

var extype=[[[105]],[[105]]],ex=mod(T([extype]),funcs([0]),exports([exp('x',0,0)]),code([body([32,0])]));
var provider=inst(ex).exports.x;show(()=>provider(null));show(()=>provider({}));
var guarded=mod(T([extype,[[],[[I32]]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([1]),exports([exp('x',0,1)]),code([body([6,I32,208,105,16,0,209,25,65,2,11])]));
var calls=0;function forbidden(x){calls++;return x}
show(()=>c(guarded,forbidden).x());show(()=>c(guarded,provider).x());print(calls);
var tunnel=mod(T([extype,[[],[]]]),sec(2,vec([imp('e','f',[0,0]),imp('e','raise',[0,1]),imp('e','gc',[0,1])])),funcs([1]),exports([exp('x',0,3)]),code([body([2,105,31,64,1,3,0,16,1,11,15,11,16,0,16,2,10])]));
var token={};try{inst(tunnel,{e:{f:provider,raise:function(){throw token},gc:function(){gc()}}}).exports.x()}catch(e){print(e===token)}
var re=mod(T([extype]),sec(2,vec([imp('env','f',[0,0])])),exports([exp('re',0,0)]));show(()=>c(re,forbidden).re(null));print(calls);"#;
const INTERNAL_EXCEPTION_SIGNATURES_RESULT: &str =
    "TypeError an exported wasm function cannot contain an invalid parameter or return value
TypeError an exported wasm function cannot contain an invalid parameter or return value
2
1
0
true
TypeError an exported wasm function cannot contain an invalid parameter or return value
0";

#[test]
fn internal_exception_signatures() {
    validated_fixture(
        INTERNAL_EXCEPTION_SIGNATURES,
        INTERNAL_EXCEPTION_SIGNATURES_RESULT,
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_internal_exception_signatures() {
    native_fixture(
        INTERNAL_EXCEPTION_SIGNATURES,
        INTERNAL_EXCEPTION_SIGNATURES_RESULT,
    );
}

const TYPED_LOCAL_INITIALIZATION: &str = r#"function T(ts){return sec(1,vec(ts.map(function(t){return [96].concat(vec(t[0]),vec(t[1]))})))}
var neg=[[[I32]],[[I32]]],nul=[99,0],nn=[100,0],f=p().neg,wrong=p().seven;
function show(q){try{print(q())}catch(e){print(e.name,e.message.split(' (evaluating')[0])}}

function local(op){return mod(T([neg,[[nn],[[I32]]]]),funcs([1]),exports([exp('x',0,0)]),code([body(op,[1,1,100,0])]))}
var read=[65,7,32,1,20,0],set=[32,0,33,1];
var cases=[read,set.concat(read),[2,64].concat(set,[11],read),[65,1,4,64].concat(set,[5,32,1,26,11],read),set.concat([2,64,11],read),[6,64].concat(set,[25,32,1,26,11],read),[65,7,32,0,34,1,21,0]];
for(var i=0;i<cases.length;i++){var m=local(cases[i]);if(WebAssembly.validate(m))print(inst(m).exports.x(f));else print('invalid')}"#;
const TYPED_LOCAL_INITIALIZATION_RESULT: &str = "invalid
-7
invalid
invalid
-7
invalid
-7";

#[test]
fn typed_local_initialization() {
    validated_fixture(
        TYPED_LOCAL_INITIALIZATION,
        TYPED_LOCAL_INITIALIZATION_RESULT,
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_typed_local_initialization() {
    native_fixture(
        TYPED_LOCAL_INITIALIZATION,
        TYPED_LOCAL_INITIALIZATION_RESULT,
    );
}

const PRECISE_TAG_CONTRACTS: &str = r#"function T(ts){return sec(1,vec(ts.map(function(t){return [96].concat(vec(t[0]),vec(t[1]))})))}
var neg=[[[I32]],[[I32]]],nul=[99,0],nn=[100,0],f=p().neg,wrong=p().seven;
function show(q){try{print(q())}catch(e){print(e.name,e.message.split(' (evaluating')[0])}}

function M(ty){return mod(T([neg,[[ty],[]],[[ty],[ty]]]),funcs([2]),sec(13,[1,0,1]),exports([exp('tag',4,0),exp('x',0,0)]),code([body([6,ty[0],ty[1],32,0,8,0,7,0,11])]))}
var q=inst(M(nn)).exports;print(q.x(f)===f);
show(()=>new WebAssembly.Exception(q.tag,[wrong]).getArg(q.tag,0)===wrong);
show(()=>new WebAssembly.Exception(q.tag,[null]).getArg(q.tag,0));
show(()=>new WebAssembly.Exception(q.tag,[f]).getArg(q.tag,0)===f);
function pass(t,ty){var b=mod(T([[[],[]],neg,[[ty],[]]]),sec(2,vec([imp('env','t',[4,0,2])])),exports([exp('t',4,0)]));return inst(b,{env:{t:t}}).exports.t===t}
show(()=>pass(q.tag,[100,1]));show(()=>pass(q.tag,[99,1]));show(()=>pass(q.tag,[100,0]));show(()=>pass(new WebAssembly.Tag({parameters:['funcref']}),[99,1]));"#;
const PRECISE_TAG_CONTRACTS_RESULT: &str = "true
TypeError Argument value did not match the reference type
TypeError Argument value did not match the reference type
true
true
LinkError imported Tag env:t signature doesn't match the imported WebAssembly Tag's signature
LinkError imported Tag env:t signature doesn't match the imported WebAssembly Tag's signature
LinkError imported Tag env:t signature doesn't match the imported WebAssembly Tag's signature";

#[test]
fn precise_tag_contracts() {
    validated_fixture(PRECISE_TAG_CONTRACTS, PRECISE_TAG_CONTRACTS_RESULT);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_precise_tag_contracts() {
    native_fixture(PRECISE_TAG_CONTRACTS, PRECISE_TAG_CONTRACTS_RESULT);
}
