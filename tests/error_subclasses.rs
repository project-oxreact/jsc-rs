// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "for(let C of [Error,EvalError,RangeError,ReferenceError,SyntaxError,TypeError,URIError]){
         let p=C.prototype,d=Object.getOwnPropertyDescriptor(C,'prototype'),x=C.call({},'ok');
         if(globalThis[C.name]!==C||C.length!==1||Object.getPrototypeOf(C)!==(C===Error?Function.prototype:Error)||!(C instanceof Function)||p.constructor!==C||x.name!==C.name||!(x instanceof C)||!(x instanceof Error)||d.writable||d.enumerable||d.configurable)throw C.name;
         class D extends C{}let y=new D(17);if(y.message!=='17'||!(y instanceof D)||!Error.isError(y))throw C.name}
         print(Error.isError(Error.prototype),Error.isError(Object.create(Error.prototype)),Error.isError(new Error));
         try{null.x}catch(e){print(Error.isError(e),e instanceof TypeError)}",
        "false false true\ntrue true",
    ),
    (
        "class Base extends TypeError{constructor(m,c){super(m,{cause:c});this.t=new.target} field=3; get(){return this.message}}
         class Sub extends Base{}let a=new Sub('test',4);gc();print(a.get(),a.cause,a.t===Sub,a instanceof Sub,a instanceof TypeError,a.field);
         let B=TypeError.bind(null,'bound');print(new B().message,B().message);
         let X=new Proxy(RangeError,{});print(new X('p') instanceof RangeError,X(3).message)",
        "test 4 true true true 3\nbound bound\ntrue 3",
    ),
    (
        "let options=new Proxy({cause:undefined},{has(t,k){print('has',k);return true},get(t,k){gc();print('get',k);return t[k]}});
         let msg={[Symbol.toPrimitive](hint){print(hint);return 42}};
         let target=new Proxy(function(){},{get(t,k){print(k);return {name:'custom'}}});
         let x=Reflect.construct(TypeError,[msg,options],target);
         print(x.name,x.message,Error.isError(x),x instanceof Error,Object.hasOwn(x,'cause'),Object.keys(x).length);
         for(let k of ['message','cause']){let d=Object.getOwnPropertyDescriptor(x,k);print(d.writable,d.enumerable,d.configurable)}
         try{throw new Error({toString(){throw 7}},options)}catch(e){print(e)}
         try{new Error(Symbol(),options)}catch(e){print(e.name)}
         try{new URIError('x',{get cause(){throw 8}})}catch(e){print(e)}",
        "prototype\nstring\nhas cause\nget cause\ncustom 42 true false true 0\ntrue false true\ntrue false true\n7\nTypeError\n8",
    ),
    (
        "let g=createGlobalObject(),T=g.TypeError,F=g.eval('(function F(){})');F.prototype=null;
         let v=Reflect.construct(TypeError,['hello'],F);
         print(v instanceof T,v instanceof TypeError,v instanceof g.Error,Error.isError(v),g.Error.isError(new Error));
         class D extends T{}let d=new D();print(d instanceof T,d instanceof D,d instanceof Error,d instanceof g.Error);
         try{new T(Symbol())}catch(e){print(e instanceof T,e instanceof TypeError)}
         let t=new Proxy(F,{get(t,k){print(k);throw 3}});try{Reflect.construct(Error,[{toString(){print('unexpected')}}],t)}catch(e){print(e)}",
        "true false true true true\ntrue true false true\ntrue false\nprototype\n3",
    ),
    (
        "let C=Error;Error=class Fake{constructor(x){this.x=x}};try{throw new Error(4)}catch(e){print(e.x,e instanceof C)}
         print(globalThis.Error===Error,Error.prototype===C.prototype);Error=C;
         let X=TypeError;try{throw TypeError((TypeError=()=>6,'saved'))}catch(e){print(e instanceof X,e.message,TypeError())}
         delete globalThis.TypeError;print(typeof TypeError);try{null.x}catch(e){print(e instanceof X)}
         let e=new Error([1,2],Object.create({cause:5}));print(e.message,e.cause)",
        "4 false\ntrue false\ntrue saved 6\nundefined\ntrue\n1,2 5",
    ),
];

fn script(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{lines:?} {e:?}"));
    lines.join("\n")
}

#[test]
fn error_subclasses() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_error_subclasses() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let result = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{source}\n{result:?}"
        );
        assert_eq!(
            output(source),
            String::from_utf8(result.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
