// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{self, Script, compile};
use jsc_rs::interpreter::Error;
use std::path::PathBuf;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

const CASES: &[(&str, &str)] = &[
    (
        "function v(x=later){ var {later}={later:4};return x }
         function l(get=()=>later){let [later]=[1];return get()}
         try{v()}catch(e){print(e.name)}try{l()}catch(e){print(e.name)}",
        "ReferenceError\nReferenceError",
    ),
    (
        "function f(a=1,read=()=>a,write=v=>a=v){
           var a; a++;write(9);print(a,read())}
         function g(fn=x=>x+1){var fn;return fn(3)}
         f();print(g(),g(x=>x*2))",
        "2 9\n4 6",
    ),
    (
        "function f(x=onlyHere){if(x){var onlyHere=2}return x}
         function g(x=inner()){function inner(){return 2}return x}
         function h(fn=()=>local){let local=5;return fn()}
         print(f(1),g(3));try{f()}catch(e){print(e.name,e.message)}
         try{g()}catch(e){print(e.name)}try{h()}catch(e){print(e.name)}",
        "1 3\nReferenceError Can't find variable: onlyHere\nReferenceError\nReferenceError",
    ),
    (
        "let log='';function next(x){log+=x;return x}
         function f(a=next(1),b=next(a+2),c=next(5)){log+='!';print(a,b,c,log)}
         f(undefined,next(8),undefined); f(); f(null,false,0); f('',NaN,true)",
        "1 8 5 815!\n1 3 5 815!135!\nnull false 0 815!135!!\n NaN true 815!135!!!",
    ),
    (
        "function f(a,b=arguments.length,...tail){
           print(a,b,tail.length,arguments.length,1 in arguments);
           a=11;arguments[2]=77;print(arguments[0],tail[0],Array.isArray(tail))}
         f(); f(2,undefined); f(3,null,4)",
        "undefined 0 0 0 false\nundefined undefined true\n2 2 0 2 true\n2 undefined true\n3 null 1 3 true\n3 4 true",
    ),
    (
        "function f(a=(arguments[1]=8),b=1,...tail){
           arguments[2]=9;tail[1]=4;print(a,b,arguments[1],tail[0],arguments[3])}
         f(undefined,2,3,5)",
        "8 2 8 3 5",
    ),
    (
        "function f(x,...rest){arguments[0]=10; x++;rest.push(3);
           print(x,arguments[0],rest.join(),arguments.length);return rest}
         let a=f(1),b=f(1);print(a===b,Object.getPrototypeOf(a)===Object.getPrototypeOf([]))",
        "2 10 3 1\n2 10 3 1\nfalse true",
    ),
    (
        "function f(x=1,y=++x,z=(x+=y)){return x+y+z}
         const g=(x=2,...tail)=>x+tail.length;
         print(f(),g(),g(3,4,5),(function(...xs){return xs.join('-')})(1,2,3))",
        "10 2 5 1-2-3",
    ),
    (
        "let a=99;function check(fn){try{fn()}catch(e){print(e.name,e.message)}}
         check((a=a)=>a); check((a=typeof b,b=1)=>a);
         check((a=(()=>b)(),b=1)=>a); check((a=r,...r)=>a);
         check((a=arguments,arguments=1)=>a)",
        "ReferenceError Cannot access 'a' before initialization.\nReferenceError Cannot access 'b' before initialization.\nReferenceError Cannot access 'b' before initialization.\nReferenceError Cannot access 'r' before initialization.\nReferenceError Cannot access 'arguments' before initialization.",
    ),
    (
        "let count=0;function f(a=(b=++count),b=0){count+=10}
         try{f()}catch(e){print(e.name,count)}f(1);print(count)",
        "ReferenceError 1\n11",
    ),
    (
        "function fail(){throw 17}
         let n=0;function f(a=fail(),b=++n){n+=2;return a}
         try{f()}catch(e){print(e,n)}print(f(7),n)",
        "17 0\n7 3",
    ),
    (
        "let x=5;function f(a=x,get=()=>x){var x=9;print(a,get(),x)}
         function g(a=x,get=()=>x){let x=7;print(a,get(),x)}
         function h(x=1,get=()=>x){var x;x++;print(x,get())}
         function j(x=1,get=()=>x){x++;print(x,get())}
         f();g();h();j()",
        "5 5 9\n5 5 7\n2 1\n2 2",
    ),
    (
        "function f(x=2,get=()=>x){function x(){return 4}print(x(),get())}
         function g(a=typeof hidden){function hidden(){}print(a,typeof hidden)}
         f();g()",
        "4 2\nundefined function",
    ),
    (
        "function f(n,fn=(x=1)=>n+x){function call(){return fn()}return call()}
         function g(fn,x=fn(4),...r){arguments[0]=0;return fn(x)+r.length}
         print(f(2),f(3,()=>7),g(n=>n*2,undefined,'a','b'))",
        "3 7 18",
    ),
    (
        "function outer(x){const f=(v=arguments[0],...r)=>{x++;return v+r.length};
           print(f(undefined,2,3),x,arguments[0])}outer(2);
         function ordinary(a=arguments.length){return a}print(ordinary(),ordinary(undefined))",
        "4 3 3\n0 1",
    ),
    (
        "function f(get=function(){return rest},...rest){return get()}
         let obj={a:1};let r=f(undefined,undefined,obj);print(r.length,0 in r,r[1]===obj);
         function g(get=()=>b,a=get(),b=3){return a}
         try{g()}catch(e){print(e.name)}",
        "2 true true\nReferenceError",
    ),
    (
        "'use strict';function f(a=1,...xs){a++;try{arguments.callee}catch(e){print(e.name)}
            print(a,arguments[0],xs.join())} f(4,2,3)",
        "TypeError\n5 4 2,3",
    ),
    (
        "function f(n=3,step=()=>n){return n?step()+f(n-1):0}
         let calls=0;function once(o={n:++calls}){return o}
         let a=once(),b=once();print(f(),a===b,a.n,b.n)",
        "6 false 1 2",
    ),
    (
        "let log='';function note(x){log+=x;return x}
         function f({[note('a')]:[x=note('b'),y=x] = [],[note('c')]:z=note('d'),...r}
                     = {q:note('e')},[w=y+z]=[]){print(x,y,z,r.q,w,log)}
         f();log='';f({a:[0,false],c:null,q:1},[3])",
        "b b d e bd eabcd\n0 false null 1 3 ac",
    ),
    (
        "function f({},[],[x,y,...more],a,...[{p=x+y}={},,...tail]){
            print(x,y,more.join(),a,p,tail.length,tail[0],arguments.length)}
         f(0,'',[1,2,3,4],5);f(true,[],[2,4],6,{p:0},7,8)",
        "1 2 3,4 5 3 0 undefined 4\n2 4  6 0 1 8 7",
    ),
    (
        "const f=({key,[key]:x,...r},...{0:first=x,length:n,...more})=>
           print(x,r.q,Object.keys(r).join(),first,n,more[1],Object.keys(more).join());
         f({key:'p',p:7,q:3},undefined,9);
         const g=(...[...[...r]])=>r.join();print(g(1,2,3))",
        "7 3 q 7 2 9 1\n1,2,3",
    ),
    (
        r"function f([x,,y='!',...r]='\ud83d\ude00a'){print(x.length,y,r.length,r[0],0 in r)}
          f();f(['a',,null,,5])",
        "2 ! 0 undefined false\n1 null 2 undefined true",
    ),
    (
        "function f(a,{x},b){a++;x++;arguments[2]=8;
            print(a,arguments[0],x,arguments[1].x,b,arguments[2]);
            try{arguments.callee}catch(e){print(e.name)}}
         f(1,{x:2},3)",
        "2 1 3 2 3 8\nTypeError",
    ),
    (
        "function f([x=(arguments[1]=[90],arguments[2]=80,arguments.length)], [y], ...[z]){
            print(x,y,z,arguments[1][0],arguments[2])}
         f([], [2], 3);
         function g({a=arguments.length}={},[b=arguments[0]]=[]){print(a,b)}
         g();g(undefined,[])",
        "3 2 3 90 80\n0 undefined\n2 undefined",
    ),
    (
        "function outer(x){let f=({v=arguments[0]},...[a])=>{x++;return v+a};
            print(f({},3),x,arguments[0])}outer(2);
         function shadow({a:[arguments]},[b=arguments]){return ()=>arguments+b}
         let read=shadow({a:[7]},[]);print(read())",
        "5 3 3\n14",
    ),
    (
        "function check(fn){try{fn()}catch(e){print(e.name,e.message)}}
         let a=9;check(([a=a]=[])=>a);check(({[y]:x,y}={})=>x);
         check(([a=typeof b]=[],{b}={})=>a);
         check(function([a=arguments]=[],{x:arguments}={}){});
         check((...[f=()=>tail,n=f(),...tail])=>n)",
        "ReferenceError Cannot access 'a' before initialization.\nReferenceError Cannot access 'y' before initialization.\nReferenceError Cannot access 'b' before initialization.\nReferenceError Cannot access 'arguments' before initialization.\nReferenceError Cannot access 'tail' before initialization.",
    ),
    (
        "let saved;function fail(){throw 9}
         function f({x=1,fn=(saved=()=>x+y),y=fail()}){print('body')}
         try{f({})}catch(e){print(e)}try{saved()}catch(e){print(e.name)}
         f({y:4});print(saved())",
        "9\nReferenceError\nbody\n5",
    ),
    (
        "function make({x,read=()=>arguments[0].x},[y]){
            return ()=>{arguments[0].x++;return x+y+read()}}
         let a=make({x:1},[2]);print(a(),a());
         function f(x,[first,...tail]=arguments){x=5;print(first,tail.join(),arguments[0])}
         f(1,undefined,3,4)",
        "5 6\n1 ,3,4 1",
    ),
    (
        "function make({fn},[x],...{length:n}){function inner(){return fn(++x)+n}
            return inner}
         let k=make({fn:x=>x*2},[3],1,2);print(k(),k());
         Array.prototype.c=500;function f(...{c}){return c}print(f(1,2))",
        "10 12\n500",
    ),
    (
        "function make([x,get=()=>++x],{fn=()=>get()+y,y=x}){return fn}
         let f=make([2],{}),g=make([7],{});print(f(),g(),f());
         function h(a=()=>r,...[b=()=>a,...r]){return b}
         let b=h(undefined,undefined,42);print(b()()[0])",
        "5 15 6\n42",
    ),
    (
        "function f({x,read=()=>x}){var [x]=[x+1];print(x,read());return read}
         let read=f({x:3});print(read());
         function g([fn=x=>x+1,v=fn(2)]){var fn;return fn(v)}
         print(g([]),g([n=>n*2]))",
        "4 3\n3\n4 8",
    ),
    (
        "function f({a=local}){var [local]=[3];return a}
         function g({[key]:v}){let {key}={key:'x'};return v}
         function h([read=()=>hidden]){function hidden(){}return read}
         print(f({a:4}));try{f({})}catch(e){print(e.name)}
         try{g({})}catch(e){print(e.name)}
         let read=h([]);try{read()}catch(e){print(e.name)}",
        "4\nReferenceError\nReferenceError\nReferenceError",
    ),
    (
        "let n=0;function f({},[x],{z=++n}){n++}
         try{f(null,[],{})}catch(e){print(e.name,n)}
         try{f(1,3,{})}catch(e){print(e.name,n)}
         try{f(1,[])}catch(e){print(e.name,n)}
         f(false,[],{});print(n)",
        "TypeError 0\nTypeError 0\nTypeError 0\n2",
    ),
    (
        "'use strict';function sum({n},[get=()=>n]=[]){return n?sum({n:n-1})+get():0}
         function f({p,...r}){print(p,r.p,r.q)}
         let obj={q:3};Object.setPrototypeOf(obj,{p:7});f(obj);print(sum({n:4}))",
        "7 undefined 3\n10",
    ),
];

const INVALID: &[&str] = &[
    "function f(a,a=1){}",
    "(a=0,a)=>a",
    "function f(a,...a){}",
    "function f(...xs,y){}",
    "function f(...xs,){}",
    "(...xs=[])=>xs",
    "function f(a=0){'use strict'}",
    "(...xs)=>{'use strict';return xs}",
    "'use strict';function f(arguments=0){}",
    "function f(a=1){let a}",
    "function f({x},[x]){}",
    "({a:x},x)=>x",
    "function f({x}){'use strict'}",
    "function f(...[x],y){}",
    "function f({x},...{x}){}",
    "function f({x,...r,y}){}",
    "function f([x]){let {x}={}}",
    "'use strict';function f({x:arguments}){}",
];

#[test]
fn parameter_initialization() {
    for &(source, expected) in CASES {
        let mut lines = Vec::new();
        script(source)
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}

#[test]
fn invalid_parameter_syntax() {
    for source in INVALID {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Parse(_))
            ),
            "{source}"
        );
    }
}

#[test]
fn rest_copy_is_budgeted_and_handles_wide_indices() {
    let names = (0..300)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let values = (0..310)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let pattern = script(&format!(
        "function f([{names}],x,...[y]){{return a299+x+y}} f([{values}],7,11)"
    ));
    assert_eq!(pattern.execute_value(10000).unwrap().to_number(), 317.);
    let sparse = script("function f([...r]){} let a=[];a.length=4294967295;f(a)");
    assert!(matches!(
        sparse.execute_value(500),
        Err(Error::BudgetExceeded(_))
    ));
    let code = script(&format!(
        "function f({names},...r){{return a299+r[0]+r.length}} f({values})"
    ));
    assert_eq!(code.execute_value(5000).unwrap().to_number(), 609.);
    let code = script(&format!("function f(...r){{return r.length}} f({values})"));
    assert!(matches!(
        code.execute_value(500),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(code.execute_value(1000).unwrap().to_number(), 310.);
}

#[test]
fn default_callback_retains_its_defining_frame() {
    let source =
        "function make(x,fn=()=>x){return fn}function call(x,fn){return fn()}call(4,make(3))";
    assert_eq!(script(source).execute_value(1000).unwrap().to_number(), 3.);
}

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_SOURCE and timeout"]
fn native_parameters() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let rust = env!("CARGO_BIN_EXE_jsc");
    let run = |bin: &std::ffi::OsStr, args: &[&std::ffi::OsStr]| {
        let out = Command::new("timeout")
            .arg("20s")
            .arg(bin)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{bin:?} {args:?}: {out:?}"
        );
        out.stdout
    };
    for &(source, _) in CASES {
        let args = ["-e".as_ref(), source.as_ref()];
        assert_eq!(run(rust.as_ref(), &args), run(&native, &args), "{source}");
    }
    for source in INVALID {
        let out = Command::new("timeout")
            .arg("10s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            out.status.code() == Some(3)
                && String::from_utf8_lossy(&out.stdout).contains("SyntaxError"),
            "{source}: {out:?}"
        );
    }
    let stress = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for file in [
        "rest-parameter-and-default-arguments.js",
        "duplicated-callee-and-parameter.js",
        "for-of-fast-array-aliasing-parameters.js",
    ] {
        let path = stress.join(file);
        let args = [path.as_os_str()];
        // The hot loop also pays for checking script iterator dispatch.
        let rust_args: &[&std::ffi::OsStr] = if file == "for-of-fast-array-aliasing-parameters.js" {
            &[
                "--max-instructions".as_ref(),
                "20000000".as_ref(),
                path.as_os_str(),
            ]
        } else {
            &args
        };
        assert_eq!(run(rust.as_ref(), rust_args), run(&native, &args), "{file}");
    }
}
