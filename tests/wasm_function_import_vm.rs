// SPDX-License-Identifier: BSD-3-Clause
//! WebAssembly functions imported from another instance: linking an exported function (also one a
//! table holds and no export names), the signature check and its message, the same function
//! object when the importer exports or tabulates it again, traps and the one budget across
//! instances, and lifetime. JavaScript imports run on VM frames. The live tests compare the
//! real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_function_import_vm -- --include-ignored
//! ```

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules, then one independent statement per line, and what
/// the pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_function_import_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_function_import_vm/corpus.golden");

fn lines(source: &str) -> Vec<String> {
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
        .unwrap_or_else(|error| panic!("{error:?}: {}", source.lines().last().unwrap_or("")));
    out
}

/// The corpus up to its first test, which defines the modules and helpers.
fn prelude() -> &'static str {
    let end = CORPUS.find("t('").expect("the corpus has tests");
    &CORPUS[..end]
}

fn program(body: &str) -> String {
    format!("{}\n{body}", prelude())
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let printed = lines(CORPUS).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len());
    assert!(expected.len() > 60, "{} lines", expected.len());
}

/// Programs the native shell runs and prints the same here, spelled out beside the corpus: what
/// an import of a function of another instance is.
const SPELLED_OUT: &[(&str, &[&str])] = &[
    (
        // The same object on both sides, however the importer hands it out.
        "var q = p(), d = c(CADD, q.add);
print(d.re === q.add, d.re2 === q.add, d.tab.get(0) === q.add, d.call === q.add, d.call(2, 3));",
        &["true true true false 5"],
    ),
    (
        // A function only a table names is imported as itself.
        "var q = p(), h = q.tab.get(2), d = c(CNEG, h);
print(d.re === h, d.re.name, d.call(21), d.tab.get(0) === h);",
        &["true 8 42 true"],
    ),
    (
        // A chain of imports is one function.
        "var q = p(), d = c(CADD, q.add), e = c(CADD, d.re), f = c(CADD, e.re2);
print(f.re === q.add, f.call(8, 9));",
        &["true 17"],
    ),
    (
        // The signature must be the one the module imports, and the message is the engine's.
        "try { c(CSEVEN, p().add) } catch (e) { print(e.name, e.message.split(' (evaluating')[0]) }
try { c(CI64, p().neg) } catch (e) { print(e.name, e.message.split(' (evaluating')[0]) }",
        &[
            "LinkError imported function env:f signature doesn't match the provided WebAssembly function's signature",
            "LinkError imported function env:f signature doesn't match the provided WebAssembly function's signature",
        ],
    ),
    (
        // A trap in the callee is the importer's trap, and both go on.
        "var q = p(), d = c(CADD, q.div);
try { d.call(1, 0) } catch (e) { print(e.name, e.message.split(' (evaluating')[0]) }
try { d.call(-2147483648, -1) } catch (e) { print(e.name, e.message.split(' (evaluating')[0]) }
print(d.call(9, 3), q.div(8, 2));",
        &[
            "RuntimeError Division by zero",
            "RuntimeError Integer overflow",
            "3 4",
        ],
    ),
];

#[test]
fn an_imported_function_is_the_function_of_the_other_instance() {
    for &(body, expected) in SPELLED_OUT {
        assert_eq!(lines(&program(body)), expected, "{body}");
    }
}

/// The same programs natively, so the expectations above are native.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_agrees_with_the_spelled_out_programs() {
    compare_with_native(&program(CYCLES));
    for &(body, expected) in SPELLED_OUT {
        let printed = compare_with_native(&program(body));
        assert_eq!(printed.lines().collect::<Vec<_>>(), expected, "{body}");
    }
}

/// Instances and functions that hold each other through properties of their own, with tables
/// reserving room, are garbage once the script lets go: a leak would fill the room.
const CYCLES: &str = r#"for (var i = 0; i < 20; i++) {
  var T = new WebAssembly.Table({ element: 'externref', initial: 1000000 });
  var q = p();
  var d = c(CADD, q.add);
  q.add.keep = { d: d, T: T, q: q };
  d.call.keep = { q: q, d: d };
}
print('cycles', q.add.keep.d.re === q.add, q.add.keep.d.call(1, 2));"#;

#[test]
fn imports_between_instances_are_collected_with_their_cycles() {
    assert_eq!(lines(&program(CYCLES)), ["cycles true 3"]);
}

/// How many tables of 8 MiB the realm lets a script hold, after `setup`, before it refuses the
/// next: the room the instances still alive have reserved is not available.
fn tables_that_fit(setup: &str) -> usize {
    // Give the producer enough initial pages to displace a table while
    // its exported function is live, independent of its declared maximum.
    let source = program(&format!(
        "var CLEAN = mod(typesec([[[I32, I32], [I32]]]), sec(2, vec([imp('env', 'f', [0, 0])])), funcs([0]), exports([exp('call', 0, 1)]), code([body([0x20, 0, 0x20, 1, 0x10, 0])]));
{setup}; churn(); churn();
var held = [];
for (var i = 0; i < 40; i++) {{ held.push(new WebAssembly.Table({{ element: 'externref', initial: 1000000 }})); print(i + 1) }}"
    ));
    let source = source.replace("lim(1,100)", "lim(100,100)");
    let mut fitted = 0;
    let result = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(100_000_000, |_| fitted += 1);
    // The `RangeError` of the realm's table budget.
    assert!(matches!(result, Err(Error::Thrown { .. })), "{result:?}");
    fitted
}

/// An instance's reservation lasts as long as the instance, and an importer keeps the instances
/// whose functions it imports, though it exports nothing of them: a function it only calls keeps
/// the room of its instance, and lets it go with the importer.
#[test]
fn an_importer_keeps_the_room_of_the_instances_it_calls() {
    let none = tables_that_fit("");
    let kept = tables_that_fit("var d = (function () { return c(CLEAN, p().add) })()");
    let dropped = tables_that_fit("(function () { c(CLEAN, p().add) })()");
    assert!(kept < none, "{kept} {none}");
    assert_eq!(dropped, none);
}

/// A callee that never ends is stopped by the one budget, through any number of importers, and
/// the error is the engine's budget error, not a hang.
#[test]
fn the_budget_bounds_a_callee_through_importers() {
    for body in [
        "var q = p(); c(CVOID, q.spin).call()",
        "var q = p(); var d = c(CVOID, q.spin); var e = c(CVOID, d.re); c(CVOID, e.call).call()",
        "var q = p(); for (var i = 0; i < 50; i++) { c(CVOID, q.spin).call() }",
    ] {
        let source = program(body);
        let result = compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(100_000_000);
        assert!(matches!(result, Err(Error::BudgetExceeded(_))), "{body}");
    }
}

#[test]
fn javascript_counted_regions() {
    // Pinned JSC observations. Force collection and mutate both storage
    // and a live global while a cold arm owns the suspended outer call.
    let diamond = r#"var b=mod(typesec([[[I32],[I32]],[[I32,111],[111,I32]]]),
 sec(2,vec([imp("env","cb",[0,0]),imp("env","x",[3,I32,1]),imp("env","y",[3,I32,1])])),
 funcs([0,0,1]),sec(5,vec([lim(1,2)])),exports([exp("run",0,3),exp("mem",2,0)]),
 code([body([35,0,65,1,106,36,0,35,1,32,0,106,36,1,65,0,35,0,59,0,1,32,0]),
 body([32,0,32,0,65,1,71,4,I32,32,0,16,1,5,32,0,16,0,11,106]),
 body([3,64,32,0,16,2,33,2,32,0,65,1,107,34,0,13,0,11,32,1,32,2],[1,1,I32])]));
var x=new WebAssembly.Global({value:"i32",mutable:true},0),y=new WebAssembly.Global({value:"i32",mutable:true},0);
var token={},n=0,q=inst(b,{env:{x:x,y:y,cb:function(arg){
 print(arg,x.value,y.value,new Uint8Array(q.mem.buffer)[1]);gc();
 if(++n===1){
   var prev=q.mem.buffer;print(q.mem.grow(1),prev.byteLength);x.value=256;
   var inner=q.run(12,token);print(inner[0]===token,inner[1]);gc();
 }
 if(n===3)throw token;return 41
}}}).exports;
var result=q.run(48,token);print(result[0]===token,result[1],x.value,y.value);
try{q.run(48,token)}catch(e){print(e===token,x.value,y.value)}"#;
    assert_eq!(
        lines(&program(diamond)),
        [
            "1 47 1175 47",
            "1 0",
            "1 267 1252 11",
            "true 42",
            "true 42 267 1252",
            "1 314 2427 58",
            "true 314 2427"
        ]
    );
    // A later wide store can trap after two short writes. Retrying after
    // growth must see the current buffer and fresh bounds.
    let kernels = r#"var ty=typesec([[[I32,I32],[I32]],[[I32,I32],[I32,I32]]]);
function loop(expr){return body([3,64].concat(expr,[33,2,32,0,65,1,107,34,0,13,0,11,32,2]),[1,1,I32])}
var b=mod(ty,funcs([1,0,0,0,0]),sec(5,vec([lim(1,2)])),
 exports([exp("m",2,0),exp("bytes",0,3),exp("swap",0,4)]),
 code([body([32,1,32,0]),body([32,0,32,1,109]),body([32,0,32,1,16,0,16,1]),
 loop([32,1,32,0,58,0,0,32,1,32,0,59,0,1,32,1,32,0,54,0,3,32,1,47,0,0,32,1,40,0,2,115,32,1,44,0,1,106]),
 loop([32,1,32,0,16,2])]));
var q=inst(b).exports;
print(q.swap(48,1),q.swap(48,3));
try{q.swap(48,0)}catch(e){print(e.name)}
print(q.bytes(48,65529));
function probe(addr){try{print(q.bytes(48,addr))}catch(e){print(e.name)}}
probe(65533);print(new Uint8Array(q.m.buffer)[65534]);probe(-2);
var prev=q.m.buffer;print(q.m.grow(0),prev.byteLength);probe(65533);
print(q.m.grow(1));probe(65533);probe(-2);print(new Uint8Array(q.m.buffer)[65536]);"#;
    assert_eq!(
        lines(&program(kernels)),
        [
            "1 0",
            "RuntimeError",
            "2",
            "RuntimeError",
            "48",
            "RuntimeError",
            "1 0",
            "RuntimeError",
            "1",
            "2",
            "RuntimeError",
            "1"
        ]
    );
}

#[test]
fn javascript_profiled_loops() {
    // Pinned shell results for changing selectors, growth, collecting
    // reentry through an import and a subsequent foreign table target.
    let globals = r#"var ty=typesec([[[I32],[I32]],[[I32,I32],[I32]]]);
var b=mod(ty,sec(2,vec([imp("env","cb",[0,0]),imp("env","g",[3,I32,1])])),funcs([0,0,1]),tabs([[FUN,4,5]]),exports([exp("t",1,0),exp("run",0,3),exp("read",0,1),exp("inc",0,2)]),sec(9,vec([[0,65,0,11,4,1,2,1,0]])),code([body([35,0]),body([35,0,65,1,106,36,0,35,0]),body([3,64,32,0,32,0,32,1,113,17,0,0,33,2,32,0,65,1,107,34,0,13,0,11,32,2],[1,1,I32])]));
var g=new WebAssembly.Global({value:"i32",mutable:true},0),n=0,token={};
var q=inst(b,{env:{g:g,cb:function(x){print(x,g.value);if(++n===2)throw token;g.value=20;gc();print(q.run(4,1));q.t.set(1,q.read);gc();return 33}}}).exports;
print(q.run(48,1));g.value=100;print(q.run(48,1));print(q.run(5,3),g.value);
q.t.set(1,q.inc);q.run(48,1);try{q.run(5,3)}catch(e){print(e===token,n,g.value)}
q.t.set(1,p().neg);gc();print(q.run(5,1));q.t.set(1,null);try{q.run(4,1)}catch(e){print(e.name)}"#;
    assert_eq!(
        lines(&program(globals)),
        [
            "24",
            "124",
            "3 125",
            "22",
            "22 22",
            "3 47",
            "true 2 47",
            "-1",
            "RuntimeError"
        ]
    );
    let graphs = r#"function loop(expr){return body([3,64].concat(expr,[33,2,32,0,65,1,107,34,0,13,0,11,32,2]),[1,1,I32])}
var b=mod(typesec([[[I32],[I32]],[[I32,I32],[I32]]]),funcs([0,0,0,0,1,1,0,1,1,1]),tabs([[FUN,6,9]]),sec(5,vec([lim(1,2)])),exports([exp("t",1,0),exp("m",2,0),exp("a",0,0),exp("branch",0,2),exp("rot",0,7),exp("bytes",0,8),exp("graph",0,9)]),sec(9,vec([[0,65,0,11,6,0,1,2,3,4,5]])),code([body([32,0,65,3,106]),body([32,0,65,1,107]),body([32,0,65,1,113,4,I32,65,5,5,65,7,11,32,0,106]),body([32,0,65,3,108]),body([32,0,45,0,0,32,1,106]),body([32,0,32,1,58,0,0,32,1]),body([32,0,16,2,16,0]),loop([32,2,32,0,32,1,113,17,0,0]),loop([32,1,32,0,32,0,65,1,113,65,4,106,17,1,0]),loop([32,2,16,6])]));
var q=inst(b).exports;
print(q.rot(48,1),q.rot(48,3),q.graph(48,0));print(q.bytes(48,3),new Uint8Array(q.m.buffer)[3]);
q.t.set(1,q.branch);gc();print(q.rot(48,3));q.t.set(2,q.t.get(4));try{q.rot(4,3)}catch(e){print(e.name)}
try{q.bytes(8,65536)}catch(e){print(e.name)}q.m.grow(1);print(q.bytes(48,65536),new Uint8Array(q.m.buffer)[65536])"#;
    assert_eq!(
        lines(&program(graphs)),
        [
            "48 3587220 480",
            "1 1",
            "5580120",
            "RuntimeError",
            "RuntimeError",
            "1 1"
        ]
    );
}

#[test]
fn javascript_fused_effects() {
    // Signed byte reads, wrapping i32 indices, and the last published
    // stores before the first invalid address, as printed by pinned JSC.
    let indexed = r#"var b=mod(typesec([[[I32,I32],[I32]]]),funcs([0,0]),tabs([[FUN,1]]),sec(5,vec([lim(1,1)])),exports([exp("m",2,0),exp("run",0,1)]),sec(9,vec([[0,65,0,11,1,0]])),code([body([32,0,32,1,58,0,1,32,0,44,0,1]),body([3,64,32,2,32,1,65,2,106,32,0,65,0,17,0,0,106,33,2,32,1,65,1,106,33,1,32,0,65,1,107,34,0,13,0,11,32,2],[1,1,I32])]));
var q=inst(b).exports,a=new Uint8Array(q.m.buffer);
print(q.run(130,20),a[23],a[152]);print(q.run(4,-2),a[1],a[4]);
function check(k){try{q.run(6,k)}catch(e){print(e.name)}}
check(-3);check(65530);print(a[65533],a[65534],a[65535])"#;
    assert_eq!(
        lines(&program(indexed)),
        [
            "7747 130 1",
            "10 4 1",
            "RuntimeError",
            "RuntimeError",
            "6 5 4"
        ]
    );

    let body = r#"var b=mod(typesec([[[I32,I32],[I32]],[[I32,I32,I32],[I32]]]),sec(2,vec([imp("env","f",[0,0])])),funcs([0,0,1]),tabs([[FUN,4,6]]),sec(5,vec([lim(1,2)])),exports([exp("t",1,0),exp("m",2,0),exp("inc",0,1),exp("run",0,3)]),sec(9,vec([[0,65,0,11,3,1,2,0]])),code([body([32,0,32,0,45,0,0,65,1,106,58,0,0,32,0,45,0,1,32,1,109]),body([32,0,32,1,16,1]),body([32,0,32,1,32,2,17,0,0])]));
var calls=0, q=c(b,function(x,y){calls++;var prev=q.m.buffer;q.m.grow(1);q.t.set(2,q.inc);q.t.set(3,p().div);gc();print(prev.byteLength,q.run(65535,y,2));return x+y});
function probe(x,y,k){try{print(q.run(x,y,k))}catch(e){print(e.name)}}
for(var j=0;j<24;j++){q.run(3,1,0);q.run(4,1,1)}
probe(3,0,0);probe(3,0,1);probe(65535,1,0);probe(-1,1,1);
var old=new Uint8Array(q.m.buffer);print(old[3],old[4],old[65535]);probe(5,1,2);probe(5,1,2);
for(var j=0;j<16;j++)q.run(16,2,3);
q.t.set(0,null);gc();probe(18,3,3);probe(1,0,3);probe(0,0,0);var view=new Uint8Array(q.m.buffer);print(calls,view[5],view[65535])"#;
    assert_eq!(
        lines(&program(body)),
        [
            "RuntimeError",
            "RuntimeError",
            "RuntimeError",
            "RuntimeError",
            "26 24 1",
            "0 0",
            "6",
            "0",
            "6",
            "RuntimeError",
            "RuntimeError",
            "1 1 2"
        ]
    );
}

#[test]
fn javascript_indirect_guards() {
    let cases: &[(&str, &[&str])] = &[
        // Observed in the bounded pinned shell. Keep a caller-owned externref
        // alive across a collecting callback and a new target in the same slot.
        (
            r#"var b=mod(typesec([[[I32],[I32]],[[111,I32,I32],[111,I32]],[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0,0,2,1]),tabs([[FUN,2,4]]),exports([exp('t',1,0),exp('f',0,0),exp('a',0,1),exp('b',0,2),exp('bad',0,3),exp('run',0,4)]),sec(9,vec([[0,65,0,11,2,1,3]])),code([body([32,0,65,3,106]),body([32,0,65,1,113,4,I32,65,3,5,65,1,11,32,0,106]),body([65,9]),body([32,0,208,111,33,0,32,1,32,2,17,0,0])]));
var n=0,token={},q=c(b,function(x){n++;if(n===2)throw token;q.t.set(0,q.b);print(q.t.grow(1,q.a));gc();var inner=q.run(token,x,0);print(inner[0]===token,inner[1]);q.t.set(0,p().neg);gc();return x+8});
for(var j=0;j<16;j++)q.run(null,j,0);q.t.set(0,q.f);var r=q.run({v:7},4,0);print(r[0].v,r[1],q.run(null,6,0)[1],q.run(null,2,2)[1]);q.t.set(0,q.f);try{q.run(null,1,0)}catch(e){print(e===token,n)}q.t.set(0,null);function check(i){try{q.run(null,1,i)}catch(e){print(e.name)}}check(0);check(1);check(-1);q.t.set(0,q.a);print(q.run(null,5,0)[1])"#,
            &[
                "2",
                "true 5",
                "7 12 -6 5",
                "true 2",
                "RuntimeError",
                "RuntimeError",
                "RuntimeError",
                "8",
            ],
        ),
        (
            r#"function loop(s){return body([3,64,32,2].concat(s,[17,0,0,33,2,32,0,65,1,107,34,0,13,0,11,32,2]),[1,1,I32])}
var b=mod(typesec([[[I32],[I32]],[[],[I32]],[[I32,I32],[I32]]]),funcs([0,0,1,2,2,2]),tabs([[FUN,4,6]]),exports([exp('t',1,0),exp('constant',0,3),exp('local',0,4),exp('alternate',0,5)]),sec(9,vec([[0,65,0,11,3,0,1,2]])),code([body([32,0,65,3,106]),body([32,0,65,1,113,4,I32,65,3,5,65,1,11,34,1,32,0,106],[1,1,I32]),body([65,7]),loop([65,0]),loop([32,1]),loop([32,0,65,1,113])]));
var q=inst(b).exports;print(q.constant(32,0),q.local(32,1),q.alternate(32,0));q.t.set(0,q.t.get(1));gc();print(q.constant(66,0));q.t.set(0,null);try{q.constant(1,0)}catch(e){print(e.name)}"#,
            &["96 64 96", "132", "RuntimeError"],
        ),
        (
            r#"var b=mod(typesec([[[I32],[I32]]]),sec(2,vec([imp('env','tab',[1,FUN,0,1])])),funcs([0]),exports([exp('run',0,0)]),code([body([32,0,65,0,17,0,0])]));
var sharedTab=new WebAssembly.Table({element:'anyfunc',initial:1}),q=inst(b,{env:{tab:sharedTab}}).exports;var provider=p();sharedTab.set(0,provider.neg);for(var j=0;j<14;j++)q.run(j);print(q.run(7));sharedTab.set(0,provider.add);try{q.run(8)}catch(e){print(e.name)}var n=0,d=c(CNEG,function(x){n++;sharedTab.set(0,provider.neg);gc();return q.run(x)+1});sharedTab.set(0,d.re);gc();print(q.run(4),q.run(5),n)"#,
            &["-7", "RuntimeError", "-3 -5 1"],
        ),
    ];
    for &(body, expected) in cases {
        assert_eq!(lines(&program(body)), expected, "{body}");
    }
}

const SCRIPT: &[(&str, &[&str])] = &[
    // Direct word effects, wraparound versus memarg overflow, and
    // zero-divisor exits after a preceding aliasing store.
    (
        r#"var b=mod(typesec([[[I32,I32],[]],[[I32,I32],[I32]],[[I32],[I32]]]),funcs([0,1,2,2]),sec(5,vec([lim(1,2)])),exports([exp('mem',2,0),exp('put',0,1),exp('read',0,3)]),code([body([32,0,32,1,58,0,1]),body([32,0,32,1,16,0,32,0,45,0,1]),body([32,0,44,0,1]),body([32,0,16,2])]));
var q=inst(b).exports;for(var j=0;j<12;j++){q.put(65534,250+j);q.read(65534)}print(q.put(65534,255),q.read(65534));try{q.put(-1,3)}catch(e){print(e.name,new Uint8Array(q.mem.buffer)[0])}var prior=q.mem.buffer;print(q.mem.grow(1),prior.byteLength,q.put(65535,128),q.read(65535));"#,
        &["255 -1", "RuntimeError 0", "1 0 128 -128"],
    ),
    (
        r#"var b=mod(typesec([[[I32],[I32]],[[I32,I32],[I32,I32]]]),funcs([0,1]),sec(5,vec([lim(1,2)])),exports([exp('mem',2,0),exp('write',0,0),exp('grow',0,1)]),code([body([32,0,65,1,106,65,219,0,58,0,0,32,0,45,0,1]),body([32,0,65,55,58,0,0,32,1,64,0,32,0,45,0,0,32,0,45,0,1,106])]));
var q=inst(b).exports;for(var j=0;j<9;j++)q.write(3);try{q.write(-1)}catch(e){print(e.name,new Uint8Array(q.mem.buffer)[0])}print(q.grow(65535,1).join(','));try{q.grow(131071,1)}catch(e){print(e.name,new Uint8Array(q.mem.buffer)[131071])}"#,
        &["RuntimeError 91", "1,55", "RuntimeError 55"],
    ),
    (
        r#"function pair(op){return body([65,0,65,33,58,0,0,32,0,32,1,op,65,0,65,44,58,0,0])}
var b=mod(typesec([[[I32,I32],[I32]],[[I64,I64],[I64]]]),funcs([0,1,1]),sec(5,vec([lim(1,1)])),exports([exp('mem',2,0),exp('rem',0,0),exp('div64',0,1),exp('rem64',0,2)]),code([pair(111),pair(128),pair(130)]));
var q=inst(b).exports;print(q.rem(-2147483648,-1),q.div64(-1n,4294967296n)+'',q.rem64(-1n,4294967296n)+'');try{q.rem64(7n,0n)}catch(e){print(e.name,new Uint8Array(q.mem.buffer)[0])}print(q.rem(-15,4),new Uint8Array(q.mem.buffer)[0]);"#,
        &["0 4294967295 4294967295", "RuntimeError 33", "-3 44"],
    ),
    // The same small memory kernels timed in wasm_exec, and a collecting
    // import that detaches two views around a reentrant store.
    (
        r#"function loop(step){return body([3,64].concat(step,[32,1,65,1,107,34,1,13,0,11,32,2]),[1,1,I32])}
var b=mod(typesec([[[I32],[I32]],[[I32,I32],[I32]]]),funcs([0,1,1,1,1]),sec(5,vec([lim(1,2)])),exports([exp('mem',2,0),exp('read',0,1),exp('alias',0,2),exp('mix',0,3),exp('call',0,4)]),code([body([32,0,45,0,1]),loop([32,2,32,0,44,0,0,106,32,0,47,0,1,106,33,2]),loop([32,0,32,1,59,0,0,32,2,32,0,45,0,0,106,33,2]),loop([32,2,32,1,192,106,65,5,119,33,2]),loop([32,2,32,0,16,0,106,33,2])]));
var q=inst(b).exports;new Uint8Array(q.mem.buffer).set([129,18,255],4);print(q.read(4,32),q.alias(16,32),q.mix(0,32),q.call(4,32));try{q.read(65535,1)}catch(e){print(e.name)}print(q.alias(65534,3))"#,
        &["2085472 528 1385473354 576", "RuntimeError", "6"],
    ),
    (
        r#"var b=mod(typesec([[[I32],[]],[[I32,I32],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([1]),sec(5,vec([lim(1,2)])),exports([exp('mem',2,0),exp('run',0,1)]),code([body([32,0,32,1,58,0,0,32,0,16,0,32,0,45,0,0,32,0,44,0,0,106])]));
var n=0,token={},q=c(b,function(p){n++;if(n===9){var a=q.mem.buffer;print(new Uint8Array(a)[p],q.mem.grow(0),a.byteLength);gc();print(q.run(p,130));var d=q.mem.buffer;print(q.mem.grow(1),d.byteLength);new Uint8Array(q.mem.buffer)[p]=201}if(n===11)throw token});
for(var j=0;j<8;j++)q.run(7,1);print(q.run(7,6));try{q.run(7,42)}catch(e){print(e===token,new Uint8Array(q.mem.buffer)[7])}print(q.run(131071,9),n);try{q.run(-1,4)}catch(e){print(e.name,n)}"#,
        &[
            "6 1 0",
            "4",
            "1 0",
            "146",
            "true 42",
            "18 12",
            "RuntimeError 12",
        ],
    ),
    // Typed loop OSR with a surviving externref, reentry, collection, and
    // an abrupt import followed by a fresh call to the same instance.
    (
        "var b=mod(typesec([[[I32],[I32]],[[111,I32],[111,I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([1]),exports([exp('run',0,1)]),code([body([32,0,208,111,33,0,65,0,3,0,32,1,65,1,113,4,I32,65,1,5,65,3,11,106,32,1,65,1,107,34,1,13,0,11,16,0,65,2,106])]));\
         var n=0,token={},fail=false;var q=c(b,function(x){n++;gc();if(fail)throw token;if(n===1){var a=q.run(token,11);print(a[0]===token,a[1])}return x});var a=q.run({v:7},10);print(a[0].v,a[1],n);fail=true;try{q.run(null,10)}catch(e){print(e===token,n)}fail=false;print(q.run(null,12)[1],n);",
        &["true 23", "7 22 2", "true 3", "26 4"],
    ),
    (
        r#"var b=mod(typesec([[[I32],[I32]]]),funcs([0,0,0]),exports([exp('branch',0,0),exp('nested',0,1),exp('sw',0,2)]),code([
body([2,I32,65,0,3,0,32,0,65,1,113,4,I32,65,1,5,65,3,11,106,32,0,65,3,70,13,1,32,0,65,1,107,34,0,13,0,11,11]),
body([3,64,65,6,33,1,3,64,32,2,32,0,32,1,106,106,33,2,32,1,65,1,107,34,1,13,0,11,32,0,65,1,107,34,0,13,0,11,32,2],[1,2,I32]),
body([3,64,2,I32,2,I32,2,I32,32,1,32,0,65,3,113,14,2,0,1,2,11,65,1,106,11,65,2,106,11,65,1,106,33,1,32,0,65,1,107,34,0,13,0,11,32,1],[1,1,I32])]));
var q=inst(b).exports;print(q.branch(32),q.nested(8),q.sw(32),q.nested(12));"#,
        &["60 384 72 720"],
    ),
    (
        r#"var b=mod(typesec([[[I32],[I32]],[[I32,I32],[I32,I32]]]),funcs([0,1,0,0]),exports([exp('choose',0,2),exp('trap',0,3)]),code([
body([32,1,32,0,106,34,2,32,2,106],[1,2,I32]),body([32,1,32,0]),
body([32,0,65,1,113,4,I32,32,0,16,0,5,32,0,65,11,16,1,107,11,65,1,106]),
body([3,64,65,12,32,0,65,2,107,109,26,32,0,65,1,113,4,64,65,1,26,11,32,0,65,1,107,34,0,13,0,11,32,0])]));
var q=inst(b).exports,s=0;for(var j=1;j<=24;j++)s+=q.choose(j);print(s);for(var j=0;j<3;j++)try{q.trap(6)}catch(e){print(e.name)}print(q.trap(1));"#,
        &["288", "RuntimeError", "RuntimeError", "RuntimeError", "0"],
    ),
    (
        "var b=mod(typesec([[[I32],[I32]],[[I32],[F64]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0,0,0,1]),sec(5,vec([lim(1,1)])),exports([exp('count',0,2),exp('run',0,3),exp('mix',0,4)]),code([body([32,0,65,3,106]),body([3,64,32,1,16,1,33,1,32,0,65,1,107,34,0,13,0,11,32,1],[1,1,I32]),body([32,0,16,2,16,0]),body([65,0,32,0,58,0,1,65,0,44,0,1,178,67,0,0,0,64,148,187])]));var n=0;var q=c(b,function(x){if(++n===9){gc();print(q.count(11));gc()}return x+1});for(var j=0;j<10;j++){var result=q.run(16);var value=q.mix(255)}print(result,n,value)",
        &["33", "49 10 -2"],
    ),
    (
        "var b=mod(typesec([[[],[]],[[I32],[I64]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([1]),sec(5,vec([lim(1,2)])),exports([exp('read',0,1),exp('mem',2,0)]),code([body([32,0,16,0,41,0,0])]));var n=0;var q=c(b,function(){if(++n===9){var old=q.mem.buffer;q.mem.grow(1);new Uint8Array(q.mem.buffer)[65537]=29;gc();print(old.byteLength)}});for(var j=0;j<8;j++)q.read(0);print(q.read(65537).toString(),q.read(65537).toString());try{q.read(-1)}catch(e){print(e.name)}",
        &["0", "29 29", "RuntimeError"],
    ),
    (
        "var b=mod(typesec([[[I32],[I32]],[[I32,I32],[I32]]]),funcs([0,1]),exports([exp('spin',0,0),exp('div',0,1)]),code([body([2,64,3,64,32,0,65,1,107,34,0,14,2,1,0,0,11,11,32,0]),body([32,0,32,1,109])]));var q=inst(b).exports;print(q.spin(11));for(var j=0;j<8;j++)q.div(11,3);function d(a,b){try{print(q.div(a,b))}catch(e){print(e.name)}}d(-2147483648,-1);d(7,0);d(-9,2)",
        &["0", "RuntimeError", "RuntimeError", "-4"],
    ),
    (
        "var b=mod(typesec([[[111],[111]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0,0]),tabs([[FUN,1,1]]),exports([exp('t',1,0),exp('f',0,0),exp('id',0,1),exp('go',0,2)]),code([body([32,0]),body([32,0,65,0,17,0,0])]));var n=0;var q=c(b,function(x){if(++n===9){q.t.set(0,q.id);gc();print(q.go(x)===x);gc()}return x});q.t.set(0,q.f);for(var j=0;j<10;j++){var obj={v:j};if(q.go(obj)!==obj)throw 1}print(n);q.t.set(0,null);try{q.go(obj)}catch(e){print(e.name)}q.t.set(0,q.id);print(q.go(obj).v)",
        &["true", "9", "RuntimeError", "9"],
    ),
    (
        "var b=mod(typesec([[[],[]],[[111],[111,I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([1]),sec(5,vec([lim(1,2)])),exports([exp('go',0,1),exp('mem',2,0)]),code([body([32,0,208,111,33,0,16,0,65,128,128,4,45,0,0])]));var n=0;var q=c(b,function(){gc();if(++n===1){var old=q.mem.buffer;q.mem.grow(1);new Uint8Array(q.mem.buffer)[65536]=71;var inner=q.go({v:8});print(inner[0].v,inner[1],old.byteLength);gc()}});var r=q.go({v:19});print(r[0].v,r[1],n)",
        &["8 71 0", "19 71 2"],
    ),
    (
        "var b=mod(sec(1,vec([[96,1,I32,1,I32],[96,2,100,0,I32,1,I32]])),funcs([0,1]),exports([exp('f',0,0),exp('x',0,1)]),code([body([32,0,65,1,106]),body([32,1,32,0,21,0])]));var q=inst(b).exports;var n=0;for(var j=0;j<80;j++)n=q.x(q.f,n);print(n)",
        &["80"],
    ),
    (
        "function T(ts){return sec(1,vec(ts.map(function(t){return [96].concat(vec(t[0]),vec(t[1]))})))} var neg=[[[I32]],[[I32]]],nul=[99,0],nn=[100,0],f=p().neg,wrong=p().seven; function show(q){try{print(q())}catch(e){print(e.name,e.message.split(' (evaluating')[0])}} var b=mod(T([neg,[[nn],[[I32]]]]),funcs([1]),exports([exp('x',0,0)]),code([body([65,9,32,0,21,0])])); var user=mod(T([neg,[[nul],[[I32]]]]),sec(2,vec([imp('env','f',[0,1])]))); WebAssembly.instantiate(b).then(function(r){var x=r.instance.exports.x;gc();print(x(f));return WebAssembly.instantiate(user,{env:{f:x}})}).then(function(){print('miss')},function(e){print(e.name)})",
        &["-9", "LinkError"],
    ),
    (
        "var b=mod(typesec([[[111,FUN,I32],[111,FUN,I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),exports([exp('x',0,1)]),code([body([32,0,32,1,32,2,18,0])]));var n=0,o={},f=p().neg,z=c(b,function(a,g,x){n++;if(x===1){var y=z.x(a,g,0);print(y[0]===o,y[1]===f,y[2]);gc()}return [a,g,x+8]});var r=c(b,z.x).x(o,f,1);print(r[0]===o,r[1]===f,r[2],n)",
        &["true true 8", "true true 9 2"],
    ),
    (
        "var b=mod(typesec([[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0,0]),exports([exp('x',0,1),exp('y',0,2)]),code([body([6,I32,18,0,25,65,1,11]),body([6,I32,16,1,25,65,2,11])]));var o={},n=0,z=c(b,function(){return {valueOf:function(){n++;gc();throw o}}});try{z.x()}catch(e){print(e===o)}print(z.y(),n)",
        &["true", "2 2"],
    ),
    (
        "var b=mod(typesec([[[I32],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),exports([exp('x',0,1)]),code([body([32,0,18,0,0])]));var n=0,z=c(b,function(v){n++;gc();return {valueOf:function(){n++;return v+3}}});print(z.x(4),n,c(b,p().neg).x(3));var q=p().neg;for(var i=0;i<36;i++)q=c(b,q).x;print(q(6))",
        &["7 2 -3", "-6"],
    ),
    (
        "var o={},b=mod(typesec([[[],[]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0,0]),exports([exp('x',0,1),exp('y',0,2)]),code([body([6,64,18,0,25,11]),body([6,64,16,1,25,15,11,0])]));var n=0,z=c(b,function(){n++;throw o});try{z.x()}catch(e){print(e===o)}print(z.y(),n)",
        &["true", "undefined 2"],
    ),
    (
        "var n=0,b=mod(typesec([[[],[]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),sec(8,[1]),code([body([18,0])]));inst(b,{env:{f:function(){n++}}});print(n)",
        &["1"],
    ),
    (
        "var ty=typesec([[[I32,111],[]],[[],[I32]]]);var tag=new WebAssembly.Tag({parameters:['i32','externref']});var b=mod(ty,sec(2,vec([imp('e','tag',[4,0,0]),imp('e','obj',[3,111,0])])),funcs([1]),exports([exp('x',0,0)]),code([body([65,33,35,0,8,0])]));var obj={};var f=inst(b,{e:{tag:tag,obj:obj}}).exports.x;var d=mod(ty,sec(2,vec([imp('e','f',[0,1]),imp('e','tag',[4,0,0])])),funcs([1]),exports([exp('x',0,1)]),code([body([6,I32,16,0,7,0,26,11])]));var x=inst(d,{e:{tag:tag,f:f}}).exports.x;print(x());try{f()}catch(e){gc();print(e.is(tag),e.getArg(tag,1)===obj)}",
        &["33", "true true"],
    ),
    (
        "var b=mod(typesec([[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),exports([exp('x',0,1)]),code([body([6,I32,16,0,25,65,3,11])]));var err;try{p().boom()}catch(e){err=e}function test(f){try{print(c(b,f).x())}catch(e){print(e.name,e===err)}}test(function(){return p().boom()});test(function(){throw new WebAssembly.RuntimeError('js')});test(function(){throw err});test(function(){try{p().boom()}catch(e){throw e}});test(function(){throw new RangeError()});test(function(){throw new TypeError()});var bad=mod(tabs([[FUN,1]]),sec(9,vec([[0,65,2,11,0]])));test(function(){inst(bad)});test(function(){return 1n});test(function(){return Symbol()});test(function(){gc();err.name='Changed';throw err});test(function(){throw new Proxy(err,{})})",
        &[
            "RuntimeError false",
            "3",
            "RuntimeError true",
            "RuntimeError false",
            "3",
            "3",
            "3",
            "3",
            "3",
            "Changed true",
            "3",
        ],
    ),
    (
        "var b=mod(typesec([[[],[]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),sec(8,[1]),code([body([6,64,16,0,25,11])]));var m=new WebAssembly.Module(b);var p1=WebAssembly.instantiate(m,{env:{f:function(){print('start');Promise.resolve(0).then(function(){print('inner')});throw 2}}});p1.then(function(i){print(i instanceof WebAssembly.Instance)});print('sync');Promise.resolve(0).then(function(){print('job')})",
        &["sync", "job", "start", "inner", "true"],
    ),
    (
        "var b=mod(typesec([[[],[]],[[],[111]]]),sec(2,vec([imp('env','f',[0,0]),imp('env','g',[3,111,1])])),funcs([1]),exports([exp('x',0,1)]),code([body([35,0,16,0])]));var g=new WebAssembly.Global({value:'externref',mutable:true});var obj={};g.value=obj;var count=0;var q=inst(b,{env:{g:g,f:function(){if(++count===1){print(q.x()===obj);gc()}else{g.value=null;gc()}}}}).exports;print(q.x()===obj,count)",
        &["true", "true 2"],
    ),
    (
        "var log=[];var err={};var d=c(CONS([],[I32,I32]),function(){var o={};o[Symbol.iterator]=function(){var i=0;return {next:function(){log.push(++i);if(i===4)throw err;return {done:false,value:2}}}};return o});try{d.call()}catch(e){print(e===err,log.join())}",
        &["true 1,2,3,4"],
    ),
    (
        "var log=[];var d=c(CONS([],[I32,111,I64]),function(){return [{valueOf:function(){log.push(1);return 3}},d,{valueOf:function(){log.push(2);gc();return 5n}}]});var a=d.call();print(a[0],a[1]===d,a[2],log.join())",
        &["3 true 5 1,2"],
    ),
    (
        "var r=createGlobalObject();var m=new r.WebAssembly.Module(CNEG);var x=new r.WebAssembly.Instance(m,{env:{f:function(x){'use strict';print(this===undefined);return x+2}}}).exports;print(x.re instanceof r.Function,x.call instanceof r.Function,x.call(3));try{new r.WebAssembly.Instance(m,{env:{f:1}})}catch(e){print(e instanceof r.WebAssembly.LinkError,e instanceof WebAssembly.LinkError)}",
        &["true", "true true 5", "true false"],
    ),
    (
        "var r=createGlobalObject();var m=new r.WebAssembly.Module(CONS([],[I32,I32]));var q=new r.WebAssembly.Instance(m,{env:{f:function(){return [3,4]}}}).exports;var a=q.call();print(a instanceof r.Array,a instanceof Array,a[0]+a[1]);var t=new r.WebAssembly.Tag({parameters:['i32']});var e=new WebAssembly.Exception(t,[8]);print(e.is(t),e.getArg(t,0))",
        &["true false 7", "true 8"],
    ),
    (
        "var r=createGlobalObject();var m=new r.WebAssembly.Module(STARTI);var o={};r.WebAssembly.instantiate(m,{env:{f:function(){throw o}}}).catch(function(e){print(e===o)});print('sync')",
        &["sync", "true"],
    ),
    (
        "function make(){var tag=new WebAssembly.Tag({parameters:[]});return new WebAssembly.Exception(tag,[],{traceStack:true})}var e=make();gc();print(typeof e.stack,e.stack.indexOf('make@')===0,Object.hasOwn(e,'stack'),Reflect.ownKeys(e).length);Error.stackTraceLimit=0;print(make().stack==='')",
        &["string true false 0", "true"],
    ),
    (
        "var tag=new WebAssembly.Tag({parameters:[]});var o={};try{new WebAssembly.Exception(tag,[],{get traceStack(){throw o}})}catch(e){print(e===o)}var e=new WebAssembly.Exception(tag,[],{traceStack:1});var get=Object.getOwnPropertyDescriptor(WebAssembly.Exception.prototype,'stack').get;print(get.call(e)===e.stack,typeof e.stack)",
        &["true", "true string"],
    ),
    (
        "var b=mod(typesec([[[],[I32]],[[],[]]]),sec(2,vec([imp('e','t',[1,FUN,0,2]),imp('e','f',[0,0])])),funcs([1]),exports([exp('init',0,1),exp('f',0,0)]),sec(9,vec([[1,0,2,0,0]])),code([body([65,0,65,0,65,2,252,12,0,0,252,13,0])]));var tab=new WebAssembly.Table({element:'funcref',initial:2});var q=inst(b,{e:{t:tab,f:function(){return 4}}}).exports;q.init();gc();print(q.f===tab.get(1),tab.get(0)());try{q.init()}catch(e){print(e.name)}",
        &["true 4", "RuntimeError"],
    ),
    (
        "var b=mod(typesec([[[],[]]]),sec(2,vec([imp('e','t',[1,FUN,0,2])])),funcs([0,0]),tabs([[FUN,2]]),exports([exp('local',1,1),exp('copy',0,0),exp('bad',0,1)]),code([body([65,0,65,0,65,2,252,14,1,0,65,1,65,0,65,1,252,14,0,1]),body([65,1,65,0,65,2,252,14,0,1])]));var tab=new WebAssembly.Table({element:'funcref',initial:2});var f=c(CNEG,function(x){return x+1}).re;tab.set(0,f);var q=inst(b,{e:{t:tab}}).exports;q.copy();gc();print(tab.get(1)===f,q.local.get(0)===f,q.local.get(1)===null);try{q.bad()}catch(e){print(e.name,tab.get(1)===f)}",
        &["true true true", "RuntimeError true"],
    ),
    (
        "var b=mod(typesec([[[I32],[I32]]]),sec(2,vec([imp('e','t',[1,FUN,0,1]),imp('e','f',[0,0])])),funcs([0]),exports([exp('f',0,0),exp('x',0,1)]),sec(9,vec([[0,65,0,11,2,0,1]])),code([body([32,0,65,0,17,0,0])]));function run(tab){var q=inst(b,{e:{t:tab,f:function(x){gc();return x+1}}}).exports;print(q.f===tab.get(0),q.x===tab.get(1),tab.get(1)(6))}run(p().tab);run(new WebAssembly.Table({element:'funcref',initial:2}))",
        &["true true 7", "true true 7"],
    ),
    (
        "var b=mod(typesec([[[],[I32]]]),sec(2,vec([imp('e','t',[1,FUN,0,1]),imp('e','f',[0,0])])),sec(9,vec([[0,65,0,11,1,0],[0,65,1,11,1,0]])));var tab=new WebAssembly.Table({element:'funcref',initial:1});try{inst(b,{e:{t:tab,f:function(){return 5}}})}catch(e){print(e.name)}gc();print(tab.get(0)())",
        &["RuntimeError", "5"],
    ),
    (
        "var b=mod(typesec([[[],[]]]),sec(2,vec([imp('e','t',[1,FUN,0,1]),imp('e','f',[0,0])])),funcs([0]),sec(8,[1]),sec(9,vec([[0,65,0,11,1,0]])),code([body([65,0,17,0,0])]));var tab=new WebAssembly.Table({element:'funcref',initial:1});var o={};WebAssembly.instantiate(b,{e:{t:tab,f:function(){print(typeof tab.get(0));throw o}}}).catch(function(e){print(e===o)});print('sync')",
        &["sync", "function", "true"],
    ),
    (
        "var b=mod(typesec([[[I32],[I32]]]),sec(2,vec([imp('e','t',[1,FUN,0,1])])),funcs([0]),exports([exp('x',0,0),exp('t',1,0)]),code([body([32,0,65,0,17,0,0])]));var m=new WebAssembly.Module(b);function run(tab){var q=new WebAssembly.Instance(m,{e:{t:tab}}).exports;var w=c(CNEG,function(x){tab.set(0,p().neg);gc();return x+1});tab.set(0,w.re);print(q.t===tab,q.x(3),q.x(5));tab.set(0,p().seven);try{q.x(1)}catch(e){print(e.name)}tab.set(0,null);try{q.x(2)}catch(e){print(e.name)}}run(new WebAssembly.Table({element:'funcref',initial:1}));run(p().tab)",
        &[
            "true 4 -5",
            "RuntimeError",
            "RuntimeError",
            "true 4 -5",
            "RuntimeError",
            "RuntimeError",
        ],
    ),
    (
        "var b=mod(typesec([[[FUN],[FUN]],[[FUN],[I32]]]),sec(2,vec([imp('e','t',[1,FUN,0,1])])),funcs([0,1]),exports([exp('swap',0,0),exp('grow',0,1)]),code([body([65,0,37,0,65,0,32,0,38,0]),body([32,0,65,1,252,15,0])]));var tab=new WebAssembly.Table({element:'funcref',initial:1,maximum:2});var q=inst(b,{e:{t:tab}}).exports;var f=c(CNEG,function(x){return x+3}).re;print(q.swap(f)===null,tab.get(0)===f,q.swap(null)===f,q.grow(f),q.grow(f));gc();print(tab.get(1)===f,tab.get(1)(6))",
        &["true true true 1 -1", "true 9"],
    ),
    (
        "var b=mod(typesec([[[],[I32]],[[FUN],[]]]),sec(2,vec([imp('e','t',[1,FUN,0,1])])),funcs([1,0]),exports([exp('fill',0,0),exp('x',0,1)]),code([body([65,0,32,0,65,2,252,17,0]),body([65,1,17,0,0])]));var tab=p().tab;var q=inst(b,{e:{t:tab}}).exports;var f=c(CSEVEN,function(){return 8}).re;q.fill(f);gc();print(tab.get(0)===f,tab.get(1)===f,q.x())",
        &["true true 8"],
    ),
    (
        "var q=p();var x=c(CONS([FUN],[FUN]),function(f){gc();return f});print(x.call(q.add)===q.add,x.call(null)===null);try{x.call(function(){})}catch(e){print(e.name)}try{c(CONS([],[FUN]),function(){return 2}).call()}catch(e){print(e.name)}",
        &["true true", "TypeError", "TypeError"],
    ),
    (
        "var k=CONS([FUN,111],[111,FUN]);var q=c(CNEG,function(x){return x+1});var i=c(k,function(f,x){gc();return [x,f]});var j=c(k,i.call);var z=j.call(q.re,q);print(z[0]===q,z[1]===q.re,z[1](3))",
        &["true true 4"],
    ),
    (
        "var b=mod(typesec([[[FUN],[]],[[FUN],[FUN]]]),funcs([1]),sec(13,[1,0,0]),exports([exp('x',0,0)]),code([body([6,FUN,32,0,8,0,7,0,11])]));var f=p().seven;print(inst(b).exports.x(f)===f)",
        &["true"],
    ),
    (
        "function moduleFor(d){return mod(typesec([[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),exports([exp('x',0,1)]),code([body([6,I32,6,I32,6,I32,16,0,24,d,25,65,2,11,25,65,3,11])]))}var o={};function fail(){throw o}print(c(moduleFor(0),fail).x(),c(moduleFor(1),fail).x(),c(moduleFor(1),function(){return 4}).x());try{c(moduleFor(2),fail).x()}catch(e){print(e===o)}print(WebAssembly.validate(moduleFor(3)))",
        &["2 3 4", "true", "false"],
    ),
    (
        "var b=mod(typesec([[[I32],[]],[[],[I32]]]),funcs([1]),sec(13,[1,0,0]),exports([exp('x',0,0)]),code([body([6,I32,6,I32,65,9,8,0,24,0,7,0,11])]));print(inst(b).exports.x())",
        &["9"],
    ),
    (
        "var b=mod(typesec([[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),exports([exp('x',0,1)]),code([body([6,I32,16,0,25,6,I32,16,0,25,9,1,11,11])]));var n=0,a={},z={};var q=c(b,function(){gc();throw n++?z:a});try{q.x()}catch(e){print(e===a,n)}",
        &["true 2"],
    ),
    (
        "var b=mod(typesec([[[],[]],[[],[111]]]),sec(2,vec([imp('env','f',[0,0]),imp('env','g',[3,111,1])])),funcs([1]),exports([exp('x',0,1)]),code([body([35,0,16,0])]));var g=new WebAssembly.Global({value:'externref',mutable:true});g.value=(function(x){return function(){return x}})(42);var q=inst(b,{env:{g:g,f:function(){g.value=null;gc()}}}).exports;print(q.x()(),q.x()===null)",
        &["42 true"],
    ),
    (
        "var b=mod(typesec([[[I32],[I32]]]),funcs([0]),tabs([[FUN,1]]),exports([exp('x',0,0),exp('tab',1,0)]),code([body([32,0,65,0,17,0,0,65,0,17,0,0])]));var q=inst(b).exports;var first=c(CNEG,function(x){q.tab.set(0,p().neg);gc();return x+2});q.tab.set(0,first.re);print(q.x(3),q.x(4));q.tab.set(0,p().seven);try{q.x(1)}catch(e){print(e.name)}q.tab.set(0,null);try{q.x(2)}catch(e){print(e.name)}",
        &["-5 4", "RuntimeError", "RuntimeError"],
    ),
    (
        "var b=mod(typesec([[[],[]],[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([1]),sec(5,vec([lim(1,2)])),exports([exp('x',0,1),exp('m',2,0)]),code([body([16,0,65,0,40,2,0])]));var q=c(b,function(){q.m.grow(1);gc();new Int32Array(q.m.buffer)[0]=17});var old=new Uint8Array(q.m.buffer);print(q.x(),old.byteLength,q.m.buffer.byteLength)",
        &["17 0 131072"],
    ),
    (
        "var b=mod(typesec([[[],[]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),sec(8,[1]),code([body([6,64,16,0,25,9,0,11])]));var o={};var i={env:{f:function(){gc();throw o}}};var m=new WebAssembly.Module(b);try{new WebAssembly.Instance(m,i)}catch(e){print(e===o)}WebAssembly.instantiate(m,i).catch(function(e){print(e===o)});print('sync')",
        &["true", "sync", "true"],
    ),
    (
        "function bad(desc){var b=mod(typesec([[[],[]]]),sec(2,vec([imp('a','x',desc),imp('a','next',[0,0])])));var n=0;try{inst(b,{a:{get x(){n++;return {}},get next(){n+=10;throw 9}}})}catch(e){print(e.name,n)}}bad([3,I32,0]);bad([2,0,1]);bad([1,111,0,1])",
        &["LinkError 1", "LinkError 1", "LinkError 1"],
    ),
    (
        "var d=imp('e','g',[3,I32,0]);var b=mod(sec(2,vec([d,d])),exports([exp('a',3,0),exp('b',3,1)]));var n=0;var q=inst(b,{e:{get g(){return ++n}}}).exports;print(q.a.value,q.b.value,n)",
        &["1 2 2"],
    ),
    (
        "var d=imp('e','g',[1,111,0,1]);var b=mod(sec(2,vec([d,d])),exports([exp('a',1,0),exp('b',1,1)]));var n=0;var x=new WebAssembly.Table({element:'externref',initial:1});var y=new WebAssembly.Table({element:'externref',initial:1});var q=inst(b,{e:{get g(){return ++n===1?x:y}}}).exports;print(q.a===x,q.b===y,n)",
        &["true true 2"],
    ),
    (
        "var d=imp('e','g',[3,111,0]);var b=mod(sec(2,vec([d,d])),exports([exp('a',3,0),exp('b',3,1)]));var n=0;var x={},y={};WebAssembly.instantiate(new WebAssembly.Module(b),{e:{get g(){gc();return ++n===1?x:y}}}).then(function(i){print(i.exports.a.value===x,i.exports.b.value===y,n)})",
        &["true true 2"],
    ),
    (
        "function b(ins){return mod(typesec([[[I32],[]],[[],[I32]]]),funcs([1]),sec(13,[1,0,0]),exports([exp('x',0,0)]),code([body(ins)]))}print(inst(b([31,I32,1,0,0,0,65,11,8,0,11])).exports.x(),inst(b([2,I32,31,I32,1,0,0,0,65,8,8,0,11,11,65,5,106])).exports.x());print(WebAssembly.validate(b([31,I32,1,0,0,1,65,2,11])),WebAssembly.validate(b([31,I32,1,2,0,65,2,11])))",
        &["11 13", "false false"],
    ),
    (
        "var b=mod(typesec([[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),exports([exp('x',0,1)]),code([body([2,64,31,64,1,2,0,16,0,15,11,11,65,5])]));print(c(b,function(){throw 4}).x(),c(b,function(){return 7}).x())",
        &["5 7"],
    ),
    (
        "var b=mod(typesec([[[I32],[]],[[],[I32]]]),funcs([1,1]),sec(13,[1,0,0]),exports([exp('x',0,1)]),code([body([65,22,8,0]),body([65,3,6,I32,6,I32,16,0,7,0,9,0,11,7,0,11,106])]));print(inst(b).exports.x())",
        &["25"],
    ),
    (
        "function b(ins){return mod(typesec([[[I32],[]],[[],[I32]]]),funcs([1]),sec(13,[1,0,0]),exports([exp('x',0,0),exp('tag',4,0)]),code([body(ins)]))}print(inst(b([6,I32,65,11,8,0,7,0,11])).exports.x(),inst(b([6,I32,65,11,8,0,25,65,3,11])).exports.x(),WebAssembly.validate(b([65,3,8,1])));var q=inst(b([6,I32,65,11,8,0,7,0,9,0,11])).exports;try{q.x()}catch(e){print(e.is(q.tag),e.getArg(q.tag,0))}",
        &["11 3 false", "true 11"],
    ),
    (
        "var ty=typesec([[[I32],[]],[[],[I32]]]);var b=mod(ty,sec(2,vec([imp('env','f',[0,1]),imp('env','tag',[4,0,0])])),funcs([1]),exports([exp('x',0,1)]),code([body([6,I32,16,0,7,0,65,1,106,11])]));var tag=new WebAssembly.Tag({parameters:['i32']});var err=new WebAssembly.Exception(tag,[41]);function make(k,f){return inst(b,{env:{tag:k,f:f}}).exports}function fail(){throw err}print(make(tag,fail).x(),make(tag,c(CSEVEN,fail).call).x());try{make(new WebAssembly.Tag({parameters:['i32']}),fail).x()}catch(e){print(e===err)}",
        &["42 42", "true"],
    ),
    (
        "function b(ins){return mod(typesec([[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),exports([exp('x',0,1)]),code([body([6,I32].concat(ins,[25,65,3,11]))]))}function fail(){throw 9}var q=b([16,0]);print(c(q,fail).x(),c(q,function(){return {valueOf:fail}}).x(),c(q,function(){return 8}).x());try{c(b([0]),fail).x()}catch(e){print(e.name)}",
        &["3 3 8", "RuntimeError"],
    ),
    (
        "var b=mod(typesec([[[111],[]],[[],[111]]]),sec(2,vec([imp('env','f',[0,1]),imp('env','tag',[4,0,0])])),funcs([1]),exports([exp('x',0,1)]),code([body([6,111,16,0,7,0,11])]));var o={};print(inst(b,{env:{tag:WebAssembly.JSTag,f:function(){throw o}}}).exports.x()===o)",
        &["true"],
    ),
    (
        "var ty=typesec([[[I32],[]]]);var m=new WebAssembly.Module(mod(ty,sec(13,[1,0,0]),exports([exp('a',4,0),exp('b',4,0)])));var q=new WebAssembly.Instance(m).exports;print(q.a===q.b,q.a instanceof WebAssembly.Tag,WebAssembly.Module.exports(m)[0].kind);var h=new WebAssembly.Module(mod(ty,sec(2,vec([imp('env','f',[4,0,0])])),exports([exp('a',4,0)])));print(WebAssembly.Module.imports(h)[0].kind);print(new WebAssembly.Instance(h,{env:{f:q.a}}).exports.a===q.a,new WebAssembly.Instance(m).exports.a!==q.a);try{new WebAssembly.Instance(h,{env:{f:3}})}catch(err){print(err.name)}try{new WebAssembly.Instance(h,{env:{f:new WebAssembly.Tag({parameters:[]})}})}catch(err){print(err.name)}",
        &[
            "true true tag",
            "tag",
            "true true",
            "LinkError",
            "LinkError",
        ],
    ),
    (
        "var ty=typesec([[[I32],[]]]);print(WebAssembly.validate(mod(ty,sec(13,[1,1,0]))),WebAssembly.validate(mod(ty,sec(13,[1,0,1]))),WebAssembly.validate(mod(typesec([[[],[I32]]]),sec(13,[1,0,0]))))",
        &["false false false"],
    ),
    (
        "print(typeof WebAssembly.Tag,typeof WebAssembly.Exception,WebAssembly.Tag.length,WebAssembly.Exception.length);var a=new WebAssembly.Tag({parameters:['i32','i64','externref','f32']});var e=new WebAssembly.Exception(a,[4.5,8n,a,16777217]);gc();print(e.is(a),e instanceof WebAssembly.Exception,e instanceof Error,e.getArg(a,0),e.getArg(a,1),e.getArg(a,2)===a,e.getArg(a,3),e.stack)",
        &[
            "function function 1 2",
            "true true false 4 8 true 16777216 undefined",
        ],
    ),
    (
        "var d={get parameters(){print('get');return [{toString:function(){print('type');return 'i32'}}]}};var a=new WebAssembly.Tag(d);var e=new WebAssembly.Exception(a,[{valueOf:function(){print('arg');return 9}}],{get traceStack(){print('trace');return false}});print(e.getArg(a,{valueOf:function(){print('index');return 0}}))",
        &["get", "type", "arg", "trace", "index", "9"],
    ),
    (
        "var a=new WebAssembly.Tag({parameters:['i32']});var b=new WebAssembly.Tag({parameters:['i32']});var e=new WebAssembly.Exception(a,[5]);print(e.is(b));try{e.getArg(b,0)}catch(x){print(x.name)}try{e.getArg(a,2)}catch(x){print(x.name)}try{new WebAssembly.Exception(a,[])}catch(x){print(x.name)}try{new WebAssembly.Tag({parameters:['bad']})}catch(x){print(x.name)}",
        &["false", "TypeError", "RangeError", "TypeError", "TypeError"],
    ),
    (
        "var a=new WebAssembly.Tag({parameters:[]});var e=new WebAssembly.Exception(a,[]);var d=c(CVOID,function(){throw e});try{d.call()}catch(x){print(x===e,x.is(a))}print(WebAssembly.JSTag instanceof WebAssembly.Tag);try{new WebAssembly.Exception(WebAssembly.JSTag,[null])}catch(x){print(x.name)}",
        &["true true", "true", "TypeError"],
    ),
    (
        "var m=new WebAssembly.Memory({initial:[1],maximum:[3]});var old=m.buffer;var d=c(CSEVEN,function(){return m.grow({valueOf:function(){gc();return 1}})});print(d.call(),old.byteLength,m.buffer.byteLength)",
        &["1 0 131072"],
    ),
    (
        "var b=mod(typesec([[[],[I32]]]),sec(2,vec([imp('env','f',[0,0]),imp('env','f',[0,0])])),funcs([0]),exports([exp('call',0,2)]),code([body([16,0,16,1,106])]));var m=new WebAssembly.Module(b);var i=0;var o={get env(){print('env');return {get f(){var n=++i;gc();print('f',n);return function(){return n}}}}};var d=new WebAssembly.Instance(m,o);print(d.exports.call());try{new WebAssembly.Instance(m,{get env(){print('bad');return {f:3}}})}catch(e){print(e.name)}",
        &["env", "f 1", "env", "f 2", "3", "bad", "LinkError"],
    ),
    (
        "var tag={};try{inst(CNEG,{get env(){print('env');return {get f(){throw tag}}}})}catch(e){print(e===tag)}",
        &["env", "true"],
    ),
    (
        "var tag={};var m=new WebAssembly.Module(CSEVEN);WebAssembly.instantiate(m,{get env(){print('env');throw tag}}).catch(function(e){print(e===tag)});print('sync')",
        &["env", "sync", "true"],
    ),
    (
        "var tag={}; WebAssembly.instantiate(CSEVEN,{get env(){print('env');return {get f(){throw tag}}}}).catch(function(e){print(e===tag)});print('sync');Promise.resolve().then(function(){print('job')})",
        &["sync", "job", "env", "true"],
    ),
    (
        "var m=new WebAssembly.Module(STARTI);var o={get env(){print('env');return {get f(){print('f');return function(){print('start')}}}}};WebAssembly.instantiate(m,o).then(function(){print('done')});print('sync')",
        &["env", "f", "sync", "start", "done"],
    ),
    (
        "var n=0;var d=c(CNEG,function(x){gc();n++;return x+3});var e=c(CNEG,d.call);print(e.call(4),n,e.re===d.call)",
        &["7 1 true"],
    ),
    (
        "var d=c(CNEG,function(x){return x+1});var q=p();q.tab.set(0,d.re);print(q.tab.get(0)===d.re,q.tab.get(0)(5))",
        &["true 6"],
    ),
    (
        "var n=0;var d=c(STARTI,function(){gc();n++});print(n);var tag={};try{c(STARTI,function(){throw tag})}catch(e){print(e===tag)}",
        &["1", "true"],
    ),
    (
        "var m=new WebAssembly.Module(STARTI);WebAssembly.instantiate(m,{env:{f:function(){print('start')}}}).then(function(i){print(i instanceof WebAssembly.Instance)});print('sync');Promise.resolve().then(function(){print('job')})",
        &["sync", "job", "start", "true"],
    ),
    (
        "WebAssembly.instantiate(STARTI,{env:{f:function(){print('start')}}}).then(function(r){print(r.instance instanceof WebAssembly.Instance,r.module instanceof WebAssembly.Module)});print('sync')",
        &["sync", "start", "true true"],
    ),
    (
        "var tag={};WebAssembly.instantiate(STARTI,{env:{f:function(){throw tag}}}).catch(function(e){print(e===tag)});print('sync')",
        &["sync", "true"],
    ),
    (
        "var b=mod(typesec([[[],[]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),sec(8,[1]),code([body([16,0,0])]));WebAssembly.instantiate(new WebAssembly.Module(b),{env:{f:function(){print('once')}}}).catch(function(e){print(e instanceof WebAssembly.RuntimeError)})",
        &["once", "true"],
    ),
    (
        "var b=mod(typesec([[[],[]],[[],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([1]),sec(5,vec([lim(1,2)])),exports([exp('call',0,1),exp('m',2,0)]),code([body([16,0,63,0])]));var d=c(b,function(){d.m.grow(1);gc()});var old=d.m.buffer;print(d.call(),old.byteLength,d.m.buffer.byteLength)",
        &["2 0 131072"],
    ),
    (
        "var q = p(); var d = c(CADD, q.add); var e = c(CNEG, function () { return 1 }); print(e.call(5))",
        &["1"],
    ),
    (
        "function f(x){'use strict';print(this===undefined,arguments.length,x);return x+0.75}
      var d=c(CNEG,f); print(d.re===f,d.re===d.re2,d.tab.get(0)===d.re,d.re.name==='',d.re.length);
      print(d.call(2.5),d.re(2.5,7)); var k=c(CNEG,d.re);print(k.re===d.re,k.call(3))",
        &[
            "false true true true 1",
            "true 1 2",
            "true 2 2.5",
            "2 3.25",
            "true 1 3",
            "false 3",
        ],
    ),
    (
        "var calls=0;var d=c(CNEG,function(x){calls++;return x?d.call(x-1)+1:7});print(d.call(3),calls)",
        &["10 4"],
    ),
    (
        "var tag={};var d=c(CNEG,function(x){if(x)throw tag;return 5});try{d.call(1)}catch(e){print(e===tag)}print(d.call(0))",
        &["true", "5"],
    ),
    (
        "var tag={};var d=c(CNEG,function(x){return {valueOf:function(){if(!x)throw tag;return x+1}}});try{d.call(0)}catch(e){print(e===tag)}print(d.call({valueOf:function(){return 6}}))",
        &["true", "7"],
    ),
    (
        "var d=c(CI64,function(x){return {valueOf:function(){return x+2n}}});print(d.call(0x7fffffffffffffffn));try{c(CI64,function(){return 2}).call(1n)}catch(e){print(e.name)}",
        &["-9223372036854775807", "TypeError"],
    ),
    (
        "var d=c(CONS([F32,F64],[F32,F64]),function(x,y){return [x+1,y/2]});print(d.call(16777217,5).join(','));try{c(CONS([],[I32,I32]),function(){return [1]}).call()}catch(e){print(e.name)}",
        &["16777216,2.5", "TypeError"],
    ),
    (
        "var tag={};var d=c(CONS([111],[111]),function(x){gc();return x});print(d.call(tag)===tag,d.call(null)===null,d.call()===undefined)",
        &["true true true"],
    ),
    (
        "var d=c(CNEG,function(x){return x+1}); Promise.resolve(3).then(d.call).then(function(x){print(x)})",
        &["4"],
    ),
    (
        "var b=mod(typesec([[[I32],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),tabs([[FUN,1]]),exports([exp('call',0,1)]),sec(9,vec([[0,65,0,11,1,0]])),code([body([32,0,65,0,17,0,0,65,2,106])]));print(c(b,function(x){return x*3}).call(4))",
        &["14"],
    ),
];

#[test]
fn javascript_imports() {
    for &(body, expected) in SCRIPT {
        assert_eq!(lines(&program(body)), expected, "{body}");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_javascript_imports() {
    let (shell, lib) = live_binaries();
    for &(body, expected) in SCRIPT {
        let source = program(body);
        let file = program_file(&source);
        let native = run_program(&shell, Some(&lib), &file, &[]);
        std::fs::remove_file(file).unwrap();
        assert_eq!(native.lines().collect::<Vec<_>>(), expected, "{body}");
        assert_eq!(lines(&source), expected, "{body}");
    }
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

fn required(name: &str, value: Option<std::ffi::OsString>) -> std::ffi::OsString {
    value.unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

fn live_binaries() -> (std::ffi::OsString, std::path::PathBuf) {
    let native = required("NATIVE_JSC", std::env::var_os("NATIVE_JSC"));
    let release = required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE"));
    (native, std::path::Path::new(&release).join("lib"))
}

fn run_program(
    shell: &std::ffi::OsStr,
    library: Option<&std::path::Path>,
    file: &std::path::Path,
    extra: &[&str],
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell).args(extra).arg(file);
    if let Some(library) = library {
        command.env("LD_LIBRARY_PATH", library);
    }
    let output = command.output().expect("run the shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: {}",
        shell.to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

static PROGRAMS_WRITTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn program_file(program: &str) -> std::path::PathBuf {
    let number = PROGRAMS_WRITTEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_wasm_function_import_vm_{}_{number}.js",
        std::process::id()
    ));
    std::fs::write(&file, program).expect("write the program");
    file
}

/// Run `program` in both shells and return the output they agree on.
fn compare_with_native(program: &str) -> String {
    let (native, library) = live_binaries();
    let file = program_file(program);
    let expected = run_program(&native, Some(&library), &file, &[]);
    let actual = run_program(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        &file,
        &["--max-instructions", "100000000"],
    );
    std::fs::remove_file(&file).expect("remove the program");
    assert_eq!(
        expected.lines().count(),
        actual.lines().count(),
        "line counts"
    );
    for (index, (want, got)) in expected.lines().zip(actual.lines()).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    expected
}

/// The recorded output is what the pinned shell prints today, so it cannot rot, and the real
/// shell prints the same.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    let expected = compare_with_native(CORPUS);
    assert_eq!(expected, GOLDEN, "the recorded output is stale");
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn javascript_imports_on_opt_in_baseline() {
    for module in [
        "CNEG",
        "mod(typesec([[[I32],[I32]]]),sec(2,vec([imp('env','f',[0,0])])),funcs([0]),exports([exp('call',0,1)]),code([body([32,0,18,0])]))",
    ] {
        let source = program(&format!(
            "function next(x){{return x+1}} var q=c({module},next); var n=0; for(var j=0;j<80;j++)n=q.call(n); n",
        ));
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let actual = jsc_rs::baseline::execute_script_with_baseline(&script, 2_000_000).unwrap();
        assert_eq!(actual.value.as_scalar().unwrap().as_number(), Some(80.0));
        assert!(actual.stats.native_entries > 0);
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn javascript_imports_typed_tail_on_baseline() {
    let source = program(
        "var b=mod(sec(1,vec([[96,1,I32,1,I32],[96,2,100,0,I32,1,I32]])),sec(2,vec([imp('env','f',[0,0])])),funcs([1]),exports([exp('f',0,0),exp('x',0,1)]),code([body([32,1,32,0,21,0])]));function next(x){return x+1}var q=c(b,next);var n=0;for(var j=0;j<80;j++)n=q.x(q.f,n);n",
    );
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let actual = jsc_rs::baseline::execute_script_with_baseline(&script, 2_000_000).unwrap();
    assert_eq!(actual.value.as_scalar().unwrap().as_number(), Some(80.0));
    assert!(actual.stats.native_entries > 0);
}
