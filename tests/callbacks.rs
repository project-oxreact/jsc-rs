// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::compile;
use std::process::Command;

const SOURCE: &str = r#"
function invoke(fn, x) { return fn(x); }
function twice(fn, x) { return invoke(fn, invoke(fn, x)); }
function recursive(n) {
    if (!n) return 1;
    let captured = n;
    return invoke(function (v) { return captured * recursive(v-1); }, n);
}
function check(action) {
    try { action(); } catch(e) { return e.name; }
    return 'missed';
}
function outer(n) {
    let total = 0;
    let result = twice(x => { total += x; return x+1; }, n);
    print(total, result);
}
outer(3); outer(9);
print(recursive(5), check(() => {throw new TypeError("caught");}));
function identities(a, b) {
    print(a === a, a === b, typeof a, JSON.stringify([a,b]));
}
identities(() => 1, () => 1);
function before(fn) { return fn(fn = 42); }
print(before(x => x+1));
function keep(fn) { let a=[fn]; return invoke(a[0], 4); }
print(keep(x => x * x));
function mapped(fn) { return fn(arguments[0] === fn); }
function strict(fn) { 'use strict'; arguments[0] = 0; return fn(42); }
print(mapped(flag => flag ? 42 : 0), strict(x => x));
function shadow(f) { return f(); }
function f(){return 0;}
print(shadow(()=>7), check(42));
function counter(x) { return step => x += step; }
let inc = counter(3);
let next = inc;
inc = function (y) { return y * 2; };
print(inc(3), next(4), next(5), counter(100)(1));
function outerClosure(x) {
    function inner(){return ++x;}
    return function(){return inner();};
}
let advance = outerClosure(9);
print(advance(), advance(), check(() => { let y=0; y(); }));
function localShadow() { print(1); var print; }
print(check(()=>localShadow()), check(()=>{inc(); let inc=1;}));
function identity(fn){return fn;}
print(invoke(hoisted, 7), hoisted === hoisted, hoisted === invoke);
function hoisted(x) { return x * 6; }
function namedFactory(x) {
    function get(){return ++x}
    function sibling(){return get;}
    return [get,sibling()];
}
let a = namedFactory(9), b = namedFactory(9);
print(a[0] === a[1], a[0] === b[0], invoke(a[0]), invoke(a[1]), invoke(b[0]));
const addFive = x => x+5;
const copy = addFive;
print(copy(7), addFive === copy);
function installed(x) {
    function read() {return arguments.length;}
    arguments[0]=read;
    return x;
}
print(invoke(installed(1), 4));
function recurseDown(x) {return x ? recurseDown(x-1) : recurseDown;}
print(recurseDown(3) === recurseDown);
try {throw hoisted;} catch (f) {print(f(2));}
let list=[];
for(let k=0;k<2;k++){const fresh=()=>1;list.push(fresh);}
print(list[0]===list[1]);

function factory(x) {
    function pair(y) {
        return [identity(() => ++x + y), identity(() => --x + y)];
    }
    return pair(10);
}
let first=factory(1), second=factory(20);
print(invoke(first[0]), invoke(second[0]), invoke(first[0]), invoke(first[1]));
function escape(x) {
    try { let y = 10; throw identity(() => y + x); }
    catch (f) { throw f; }
}
try { escape(32); } catch(f) { print(invoke(f)); }
"#;

#[test]
fn inline_callbacks_follow_the_defining_activation() {
    let script = compile(&SOURCE.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut output = Vec::new();
    script
        .execute_value_with_output(10000, |args| {
            output.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    assert_eq!(
        output,
        [
            "7 5",
            "19 11",
            "120 TypeError",
            "true false function [null,null]",
            "43",
            "16",
            "42 42",
            "7 TypeError",
            "6 7 12 101",
            "10 11 TypeError",
            "TypeError ReferenceError",
            "42 true false",
            "true false 10 11 10",
            "12 true",
            "1",
            "true",
            "12",
            "false",
            "12 31 13 12",
            "42"
        ]
    );
}

#[test]
fn escaped_callback_keeps_its_own_frame() {
    let source = r#"
        function pass(fn){return fn;}
        function invoke(fn){return fn();}
        function make(x){return pass(()=>x);}
        function unrelated(x, cb){return invoke(cb);}
        let saved = make(1);
        unrelated(2, saved);
    "#;
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert_eq!(script.execute_value(1000).unwrap().to_string(), "1");
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn callback_output_matches_native() {
    let mut results = Vec::new();
    for shell in [
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"),
        env!("CARGO_BIN_EXE_jsc").into(),
    ] {
        let out = Command::new("timeout")
            .arg("15s")
            .arg(shell)
            .args(["-e", SOURCE])
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        results.push(out.stdout);
    }
    assert_eq!(results[0], results[1]);
}

#[test]
fn retired_frames_follow_heap_edges_and_reclaim_cycles() {
    let source = r#"
        function factory(n){
            let cell={};
            cell.cycle=()=>cell;
            return ()=>++n;
        }
        let saved = new Map();
        saved.set('key',{fn:factory(10)});
        Array.prototype.retained = factory(20);
        globalThis.saved = factory(30);
        function outer(f){
            let a=arguments;
            delete a[0];
            f=factory(40);
            return ()=>f();
        }
        let indirect = outer(null);
        // Retaining every invocation here exhausts the register budget.
        for(let i=0;i<60000;i++) factory(i);
        let first=saved.get('key').fn, second=[].retained, third=globalThis.saved;
        first()+second()+third()+indirect()
    "#;
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert_eq!(code.execute_value(5_000_000).unwrap().to_number(), 104.);
}

#[test]
fn callbacks_in_earlier_loop_bindings_survive_collection() {
    let code = compile(
        &r#"
        function factory(n){return ()=>++n;}
        function make(){
            let save=[];
            for (let i=0; i<3; i++){
                let get=factory(i*10);
                save.push(()=>get()+i);
            }
            return save;
        }
        let handlers=make();
        for(let j=0;j<10000;++j)factory(j);
        let a=handlers[0],b=handlers[1],c=handlers[2];
        a()+b()+c()
    "#
        .encode_utf16()
        .collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(code.execute_value(2_000_000).unwrap().to_number(), 36.);
}
