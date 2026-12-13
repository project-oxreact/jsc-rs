// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{self, compile};
use jsc_rs::parser::{self, ExprKind};
use std::{env, path::PathBuf, process::Command};

const SYNTAX: &[(&str, bool)] = &[
    ("function* g(){yield; yield 1; return yield* [2]}", true),
    ("let g=function* named(){yield yield 3}", true),
    ("({*g(){yield this},*[Symbol.iterator](){yield 1}})", true),
    ("class C{*f(){yield 1} static *g(){yield* this.h()}}", true),
    ("function* f(){yield\n1; yield (2+3); yield /x/}", true),
    (
        "function* f(){function g(yield){return yield}; yield g(1)}",
        true,
    ),
    ("function* f(){yield*;}", false),
    ("function* f(){yield\n* [1]}", false),
    ("function* f(yield){}", false),
    ("function* f(x=yield 1){}", false),
    ("function* f(){let yield=1}", false),
    ("function* f(){let x=1+yield 2}", false),
    ("function* f(){(yield)=>1}", false),
    ("class A{*constructor(){}}", false),
    ("(function* yield(){})", false),
    ("({get *g(){}})", false),
];

fn native(source: &str) -> String {
    let native = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded native wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let result = Command::new(native)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn generator_grammar() {
    for &(source, valid) in SYNTAX {
        assert_eq!(
            parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_ok(),
            valid,
            "{source}"
        );
    }
    let source = "function* f(){yield\n1;yield* [2]}";
    let p = parser::parse(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(p.functions[0].is_generator);
    let yields = p
        .expressions
        .iter()
        .filter_map(|e| match e.kind {
            ExprKind::Yield { value, delegate } => Some((value.is_some(), delegate)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(yields, [(false, false), (true, true)]);
    for source in [
        "async function* f(){}",
        "({async *f(){}})",
        "class C{async *f(){}}",
    ] {
        assert!(parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_err());
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_grammar() {
    let mut checks = String::new();
    let mut expected = vec![];
    for &(source, _) in SYNTAX {
        checks.push_str(&format!(
            "try{{new Function({source:?});print(true)}}catch(e){{print(false)}}\n"
        ));
        expected.push(
            parser::parse(&source.encode_utf16().collect::<Vec<_>>())
                .is_ok()
                .to_string(),
        );
    }
    assert_eq!(native(&checks), expected.join("\n"));
}
fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(200_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

fn check(cases: &[(&str, &str)], live: bool) {
    for &(source, expected) in cases {
        if live {
            assert_eq!(native(source), expected, "{source}");
        }
        assert_eq!(output(source), expected, "{source}");
    }
}
const RESUME:&[(&str,&str)]=&[
("function* g(x){print('body');let y=yield x; yield; return y+1}
let a=g(3); print('start'); let r=a.next(99); print(r.value,r.done);
print(a.next(8).value); r=a.next();print(r.value,r.done,a.next(1).value,a.next().done)",
"start\nbody\n3 false\nundefined\n9 true undefined true"),
("let n=0; function* g(a=++n){yield ++n;return a}
let a=g(), b=g();print(n,a.next().value,b.next().value,a.next().value,b.next().value);
function fail(){throw 7} try{(function*(x=fail()){})()}catch(e){print(e)}",
"2 3 4 1 2\n7"),
("let f=function* named(){yield named}; const h=function*(){return 3};
print(f.name,h.name,f().next().value===f,h().next().value);
try{new f()}catch(e){print(e.name)}","named h true 3\nTypeError"),
("function* g(x,y=2){} let a=g();let b=g();
print(g.name,g.length,typeof g,typeof a,a!==b,a.next===b.next,a[Symbol.iterator]()===a);
print(Object.getPrototypeOf(a)===g.prototype,Object.hasOwn(g.prototype,'constructor'),a instanceof g);
print(a.next.name,a.return.length,Object.keys(a).length,Object.keys(a.next()).join(','))",
"g 1 function object true true true\ntrue false true\nnext 1 0 value,done"),
("let o={x:4,*m(z){yield this.x+z;return arguments[0]}};let a=o.m(2);
class C{ *f(){yield this} static *h(){return this} }
let c=new C(); print(a.next().value,a.next().value,c.f().next().value===c,C.h().next().value===C)",
"6 2 true true"),
("function* f(){yield 1} let old=f.prototype;let a=f(); f.prototype={v:3};
let b=f();print(Object.getPrototypeOf(a)===old,b.v,typeof b.next);
f.prototype=null;print(f().next().value)","true 3 undefined\n1"),
("function* g(){try{it.next()}catch(e){yield e.message}return 5}
let it=g();let o={next:it.next};try{o.next()}catch(e){print(e.message)}
print(it.next().value,it.next().value)","|this| should be a generator\nGenerator is executing 5"),
("function* g(){try{yield 'x'}finally{print('never')}}let a=g(),b=g();
print(a.return(8).value,a.next().done);try{b.throw(4)}catch(e){print(e)}
try{b.throw(5)}catch(e){print(e,b.return(6).value)}","8 true\n4\n5 6"),
("function* g(){try{yield 1}catch(e){yield e;return 4}finally{yield 3}}
let a=g(),b=g();print(a.next().value,a.throw(2).value,a.next().value,a.next().value);
b.next();let r=b.return(9);print(r.value,r.done,b.next().value,b.next().done)",
"1 2 3 4\n3 false 9 true"),
("function* g(){try{try{yield 1}finally{yield 2}}finally{yield 3;return 4}}
let a=g(); print(a.next().value,a.return(7).value,a.throw(8).value,a.next().value)",
"1 2 3 4"),
("function* g(){try{yield 0}finally{yield 1}} let it=g(); it.next();
let err={};print(it.throw(err).value);try{it.next()}catch(e){print(e===err,it.next().done)}",
"1\ntrue true"),
("function make(n){return (function*(){let inc=()=>++n; yield inc;yield inc();return inc})()}
let it=make(2);let f=it.next().value;print(f(),it.next().value,f===it.next().value,f())","3 4 true 5"),
];
#[test]
fn generator_resume() {
    check(RESUME, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_resume() {
    check(RESUME, true)
}

#[test]
fn resume_charges_the_callers_budget() {
    let code = script(
        "function* g(){for(let i=0;i<12;i++)yield i}
        let a=g(); for(let i=0;i<12;i++)a.next(); a.next().done",
    );
    assert!(matches!(
        code.execute(100),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    assert!(code.execute(5000).unwrap().is_true());
}

#[test]
fn cyclic_activations_across_reclamation() {
    // Each suspension recharges the retirement threshold. Cross it with
    // bounded calls while the only link to keep is a captured object.
    let code = script(
        "function* g(n){let me=yield n;yield ()=>me;
            for(let i=0;i<6;i++)yield i;return n}
        function make(){let a=g(42);a.next();let get=a.next(a).value;
            return {get:get}}
        let holder=make(); let args=new Array(256);
        for(let i=0;i<36;i++){
            let a=g(...args);a.next();a.next(a);
            for(let j=0;j<6;j++)a.next()
        }
        let kept=holder.get();for(let i=0;i<6;i++)kept.next();
        kept.next().value",
    );
    assert_eq!(code.execute(160_000).unwrap().get_u32(), Some(42));
}
