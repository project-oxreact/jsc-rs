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
    ("function* yield(){}", true),
    ("function* g(){let f=function yield(){}}", true),
    ("function* g(){let f=()=>yield}", true),
    ("function* g(){function yield(){}}", false),
    ("function* g(x,x){}", true),
    ("function* g(){let obj={yield}}", false),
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

const RESUME: &[(&str, &str)] = &[
    (
        "function* g(x){print('body');let y=yield x; yield; return y+1}
         let a=g(3); print('start'); let r=a.next(99); print(r.value,r.done);
         print(a.next(8).value); r=a.next();print(r.value,r.done,a.next(1).value,a.next().done)",
        "start\nbody\n3 false\nundefined\n9 true undefined true",
    ),
    (
        "let n=0; function* g(a=++n){yield ++n;return a}
         let a=g(), b=g();print(n,a.next().value,b.next().value,a.next().value,b.next().value);
         function fail(){throw 7} try{(function*(x=fail()){})()}catch(e){print(e)}",
        "2 3 4 1 2\n7",
    ),
    (
        "let f=function* named(){yield named}; const h=function*(){return 3};
         print(f.name,h.name,f().next().value===f,h().next().value);
         try{new f()}catch(e){print(e.name)}",
        "named h true 3\nTypeError",
    ),
    (
        "function* g(x,y=2){} let a=g();let b=g();
         print(g.name,g.length,typeof g,typeof a,a!==b,a.next===b.next,a[Symbol.iterator]()===a);
         print(Object.getPrototypeOf(a)===g.prototype,Object.hasOwn(g.prototype,'constructor'),a instanceof g);
         print(a.next.name,a.return.length,Object.keys(a).length,Object.keys(a.next()).join(','))",
        "g 1 function object true true true\ntrue false true\nnext 1 0 value,done",
    ),
    (
        "let o={x:4,*m(z){yield this.x+z;return arguments[0]}};let a=o.m(2);
         class C{ *f(){yield this} static *h(){return this} }
         let c=new C(); print(a.next().value,a.next().value,c.f().next().value===c,C.h().next().value===C)",
        "6 2 true true",
    ),
    (
        "function* f(){yield 1} let old=f.prototype;let a=f(); f.prototype={v:3};
         let b=f();print(Object.getPrototypeOf(a)===old,b.v,typeof b.next);
         f.prototype=null;print(f().next().value)",
        "true 3 undefined\n1",
    ),
    (
        "function* g(){try{it.next()}catch(e){yield e.message}return 5}
         let it=g();let o={next:it.next};try{o.next()}catch(e){print(e.message)}
         print(it.next().value,it.next().value)",
        "|this| should be a generator\nGenerator is executing 5",
    ),
    (
        "function* g(){try{yield 'x'}finally{print('never')}}let a=g(),b=g();
         print(a.return(8).value,a.next().done);try{b.throw(4)}catch(e){print(e)}
         try{b.throw(5)}catch(e){print(e,b.return(6).value)}",
        "8 true\n4\n5 6",
    ),
    (
        "function* g(){try{yield 1}catch(e){yield e;return 4}finally{yield 3}}
         let a=g(),b=g();print(a.next().value,a.throw(2).value,a.next().value,a.next().value);
         b.next();let r=b.return(9);print(r.value,r.done,b.next().value,b.next().done)",
        "1 2 3 4\n3 false 9 true",
    ),
    (
        "function* g(){try{try{yield 1}finally{yield 2}}finally{yield 3;return 4}}
         let a=g(); print(a.next().value,a.return(7).value,a.throw(8).value,a.next().value)",
        "1 2 3 4",
    ),
    (
        "function* g(){try{yield 0}finally{yield 1}} let it=g(); it.next();
         let err={};print(it.throw(err).value);try{it.next()}catch(e){print(e===err,it.next().done)}",
        "1\ntrue true",
    ),
    (
        "function make(n){return (function*(){let inc=()=>++n; yield inc;yield inc();return inc})()}
         let it=make(2);let f=it.next().value;print(f(),it.next().value,f===it.next().value,f())",
        "3 4 true 5",
    ),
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

const DELEGATION: &[(&str, &str)] = &[
    (
        "function* inner(){let x=yield 1;return x+2}
         function* outer(){return 3+(yield* inner())}
         let a=outer();print(a.next().value);let r=a.next(4);print(r.value,r.done)",
        "1\n9 true",
    ),
    (
        "function* g(){yield* [1,,3];yield* 'a😀';return yield* new Set([7])}
         let a=g();print(a.next().value,a.next().value,a.next().value,a.next().value,a.next().value,a.next().value);
         let r=a.next();print(r.done,r.value)",
        "1 undefined 3 a 😀 7\ntrue undefined",
    ),
    (
        "function* f(){return yield* arguments}
         let a=f(1,2);print(a.next().value,a.next().value,a.next().done);
         function* g(){yield* new Uint8Array([4,5])}let b=g(); print(b.next().value,b.return(9).value)",
        "1 2 true\n4 9",
    ),
    (
        "function* inner(){try{yield 1}catch(e){yield e;return 2}finally{yield 3}}
         function* outer(){let v=yield* inner();return 10+v} let a=outer(),b=outer();
         print(a.next().value,a.throw(4).value,a.next().value,a.next().value);
         b.next();print(b.return(7).value,b.next().value)",
        "1 4 3 12\n3 17",
    ),
    (
        "function* g(o){try{return yield* o}finally{yield 5}}let a=g([1,2]);
         print(a.next().value,a.return(4).value,a.next().value);
         let b=g([1]);b.next();print(b.throw(2).value);try{b.next()}catch(e){print(e.name)}",
        "1 5 4\n5\nTypeError",
    ),
    (
        "let n=0;let item={get done(){print('done');return n>1},get value(){print('value');return 4}};
         let o={[Symbol.iterator](){print('open');return this},get next(){print('lookup');
         return function(x){n++;print(this===o,arguments.length,x);return item}}};
         function* g(){return yield* o}let a=g();let r=a.next(5);print(r===item,r.value);r=a.next(9);print(r.done,r.value)",
        "open\nlookup\ntrue 1 undefined\ndone\nvalue\nfalse 4\ntrue 1 9\ndone\nvalue\ntrue 4",
    ),
    (
        "let o={[Symbol.iterator](){return this},next(){return {value:1}},return(x){print('close',arguments.length,x);return {done:true,value:6}}};
         function* g(){yield* o;print('unexpected')}let a=g(),b=g();a.next();b.next();
         try{a.throw(3)}catch(e){print(e.name,e.message)}
         print(b.return(4).value)",
        "close 0 undefined\nTypeError The iterator, to which yield* delegated iteration, does not have a 'throw' method.\nclose 1 4\n6",
    ),
    (
        "let o={[Symbol.iterator](){return this},next(){return {}},throw(e){print(e);return {done:true,value:8}}};
         function* g(){return (yield* o)+1}let a=g();a.next();print(a.throw(3).value);
         let b=g();b.next();o.throw=null;o.return=()=>{throw 7};try{b.throw(2)}catch(e){print(e,b.next().done)}",
        "3\n9\n7 true",
    ),
    (
        "function* g(o){try{yield* o}catch(e){return e.name}}
         let o={[Symbol.iterator](){return this},next(){return 3}};
         print(g(o).next().value,g(4).next().value,g(null).next().value,g({}).next().value);
         o.next=()=>({});o.return=()=>1;o.throw=()=>null;let a=g(o),b=g(o);
         a.next();b.next();print(a.throw(1).value,b.return(2).value)",
        "TypeError TypeError TypeError TypeError\nTypeError TypeError",
    ),
];

#[test]
fn generator_delegation() {
    check(DELEGATION, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_delegation() {
    check(DELEGATION, true)
}

#[test]
fn delegation_budget() {
    let code = script(
        "function* g(){yield* { [Symbol.iterator](){return this},next(){return {done:false,value:1}}}} let a=g();for(let i=0;i<12;i++)a.next();42",
    );
    assert!(matches!(
        code.execute(200),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    assert_eq!(code.execute(5000).unwrap().get_u32(), Some(42));
}

const ITERATION: &[(&str, &str)] = &[
    (
        "function* seq(){yield 1;yield 2;return 3}
         let s=0;for(let v of seq()){s+=v} function add(x,y){return x+y}
         print(s,[0,...seq(),4].join(','),add(...seq()),Array.from(seq()).join(','),Array.from(seq(),(x,i)=>x+i).join(','))",
        "3 0,1,2,4 3 1,2 1,3",
    ),
    (
        "let o={n:4,*[Symbol.iterator](){yield this.n;yield 6}};print([...o].join(','),Array.from(o).join(','));
         class C{*[Symbol.iterator](){yield 8}}let [a]=new C(); print(a)",
        "4,6 4,6\n8",
    ),
    (
        "function* g(){try{yield 1;yield 2;yield 3}finally{print('closed')}}
         let it=g();for(let v of it){if(v===1)continue;print(v);break}print(it.next().done);
         function f(){for(let v of g())return v}print(f());
         try{for(let v of g())throw 'oops'}catch(e){print(e)}",
        "2\nclosed\ntrue\nclosed\n1\nclosed\noops",
    ),
    (
        "function* g(){try{yield 1;yield 2}finally{throw 4}}
         try{for(let x of g())throw 3}catch(e){print(e)}
         try{for(let x of g())break}catch(e){print(e)}
         function* f(){try{for(let v of g())yield v}finally{print('outer')}}
         let it=f();it.next();try{it.return(2)}catch(e){print(e)}",
        "3\n4\nouter\n4",
    ),
    (
        "function* g(){try{yield 1;yield 2;yield 3}finally{print('closed')}}
         let [x]=g();print(x);let [,y,...z]=g();print(y,z[0]);
         let it=g();let []=it;print(it.next().done)",
        "closed\n1\nclosed\n2 3\ntrue",
    ),
    (
        "function* g(){try{yield;yield 2}finally{print('closed')}}function fail(){throw 3}
         try{let [x=fail()]=g()}catch(e){print(e)}
         try{Array.from(g(),fail)}catch(e){print(e)}",
        "closed\n3\nclosed\n3",
    ),
    (
        "function* g(){yield 1;yield 2;yield 1} function* pairs(){yield ['x',2];yield ['y',3]}
         print(new Set(g()).size,new Map(pairs()).get('x'),Object.fromEntries(pairs()).y,Math.sumPrecise(g()));
         print(Object.groupBy(g(),n=>n)[1].length)",
        "2 2 3 4\n2",
    ),
    (
        "function* g(){yield 1;yield 2}let a=g();let n=0;
         a.next=function(){n++;this.next=null;return n===1?{value:9}:{done:true,get value(){throw 1}}};
         print([...a].join(','),n);let b=g();b.next=()=>4;try{for(let v of b)print(v)}catch(e){print(e.name)}",
        "9 2\nTypeError",
    ),
    (
        "function* g(){try{yield 1}finally{print('inner')}}
         function* f(){try{for(let x of g()){try{yield x}finally{yield 2}}}finally{yield 3}}
         let a=f();print(a.next().value);print(a.return(4).value);print(a.next().value);print(a.next().value)",
        "1\n2\ninner\n3\n4",
    ),
    (
        "function* g(){for(let x of [3,4]){yield ()=>x}}
         let [a,b]=g();print(a(),b())",
        "3 4",
    ),
];

#[test]
fn generator_iteration() {
    check(ITERATION, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_iteration() {
    check(ITERATION, true)
}

const IDENTITY: &[(&str, &str)] = &[
    (
        "function* g(){} let a=g();
         print(g instanceof Function,g instanceof g.constructor,a.next instanceof Function);
         print(g[Symbol.toStringTag],String(a))",
        "true true true\nGeneratorFunction [object Generator]",
    ),
    (
        "let globalValue=7; function* g(){} let C=g.constructor;
         function make(globalValue){return C({toString(){return 'yield globalValue'}})}
         let a=make(1), b=make(2);print(a!==b,a().next().value,b().next().value)",
        "true 7 7",
    ),
    (
        "function* g(x){let a=()=>++x;yield a;yield arguments[0];return x}
         let it=g(2);let inc=it.next().value;
         print(inc(),it.next().value,it.next().value,inc())",
        "3 3 3 4",
    ),
    (
        "function* g(){}let C=g.constructor;let p=Object.getPrototypeOf(g.prototype);
         print(C.name,C.length,typeof C.prototype,Object.getPrototypeOf(C)===Function);
         print(Object.getPrototypeOf(g)===C.prototype,C.prototype.prototype===p,p.constructor===C.prototype);
         let a=Object.getOwnPropertyDescriptor(g,'prototype');print(a.writable,a.configurable,a.enumerable)",
        "GeneratorFunction 1 object true\ntrue true true\ntrue false false",
    ),
    (
        "let C=(function*(){}).constructor;let g=C('a','yield a;return 5');let a=g(3);
         print(g.name,g.length,a.next().value,a.next().value);
         let f=new C('yield* [1,2]');print([...f()].join(','));
         try{C('yield','yield 2')}catch(e){print(e.name)}",
        "anonymous 1 3 5\n1,2\nSyntaxError",
    ),
    (
        "let o={*foo(a){yield a},*[Symbol.iterator](){yield 8}};class C{static *hello(x=2){yield x}}
         print(o.foo.name,o.foo.length,o[Symbol.iterator].name,C.hello.name,C.hello.length)",
        "foo 1 [Symbol.iterator] hello 0",
    ),
    (
        "function go(n){return eval('(function*(){let a=yield n; return a+n})')()}
         let x=go(3);print(x.next().value,x.next(4).value);
         function* g(n){let a=yield eval('n+1');return eval('a+n')}
         let y=g(7);print(y.next().value,y.next(2).value)",
        "3 7\n8 9",
    ),
    (
        "function* g(a){yield this.x+a}let p=new Proxy(g,{apply(t,r,a){return t.call(r,a[0]+1)}});
         let o={x:4,p:p};print(o.p(2).next().value);
         let a=g(1);try{new Proxy(a,{}).next()}catch(e){print(e.name)}",
        "7\nTypeError",
    ),
    (
        "function* seq(x){yield x;return x+1}
         async function f(){let a=seq(3);let x=await a.next().value;print(x,a.next().value)}
         f();Promise.resolve(6).then(seq).then(a=>print(a.next().value))",
        "3 4\n6",
    ),
    (
        "class Base{f(){return 3}} class Child extends Base{*g(){yield super.f();yield this}}
         let c=new Child(),it=c.g();print(it.next().value,it.next().value===c)",
        "3 true",
    ),
    (
        "function* g(){yield 2;return 5}let a=g(),next=a.next;print(next.call(a).value,Reflect.apply(next,a,[]).value);
         try{next()}catch(e){print(e.name)}",
        "2 5\nTypeError",
    ),
];

#[test]
fn generator_identity() {
    check(IDENTITY, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_identity() {
    check(IDENTITY, true)
}
