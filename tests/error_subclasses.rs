// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let C=Error;print(Object.getOwnPropertyNames(C).join(),C.stackTraceLimit,C.captureStackTrace.length);
         let d=Object.getOwnPropertyDescriptor(C,'stackTraceLimit');print(d.writable,d.enumerable,d.configurable);
         function f(){return new Error('x')}let e=f();print(Object.getOwnPropertyNames(e).join(),e.stack.split('@')[0],e.line,typeof e.column);
         let q=Object.getOwnPropertyDescriptor(e,'stack');print(q.writable,q.enumerable,q.configurable);
         C.stackTraceLimit=1;print(f().stack.split('@').length);C.stackTraceLimit=0;print(typeof f().stack,Object.hasOwn(f(),'line'));
         let g=createGlobalObject();print(typeof g.Error('f').stack,g.Error.stackTraceLimit)",
        "length,name,prototype,stackTraceLimit,captureStackTrace,isError 100 0\ntrue true true\nmessage,line,column,sourceURL,stack f 3 number\ntrue false true\n2\nundefined false\nstring 100",
    ),
    (
        "let t={};function hide(){Error.captureStackTrace(t,hide)}function outer(){hide()}outer();print(t.stack.split('@')[0],Object.getOwnPropertyNames(t).join(),Error.isError(t));
         let v={};Error.captureStackTrace(v, function absent(){});print(v.stack.length);try{Error.captureStackTrace(0)}catch(e){print(e.name,e.message)}
         let s=Error.captureStackTrace;print(s.call(null,t),t.stack.split('@')[0])",
        "outer stack false\n0\nTypeError captureStackTrace expects the first argument to be an object\nundefined global code",
    ),
    (
        "let g=createGlobalObject(),C=WebAssembly.CompileError;print(C===WebAssembly['CompileError'],C===globalThis.WebAssembly.CompileError,C!==g.WebAssembly.CompileError,typeof CompileError);
         for(let E of [C,WebAssembly.LinkError,WebAssembly.RuntimeError]){class D extends E{}let x=new D(7,{cause:'test'});print(x.name,x.message,x.cause,x instanceof D,x instanceof E,x instanceof Error,Object.getPrototypeOf(E)===Error,Error.isError(x))}
         try{new WebAssembly.Module(new Uint8Array(0))}catch(e){print(e instanceof C,e.constructor===C,Error.isError(e))}
         class Local extends WebAssembly.RuntimeError{}print(new Local('a') instanceof WebAssembly.RuntimeError);
         print(WebAssembly.LinkError('m').message);let r=Reflect.construct(C,[4],g.WebAssembly.RuntimeError);print(r instanceof g.WebAssembly.RuntimeError,r.message)",
        "true true true undefined\nCompileError 7 test true true true true true\nLinkError 7 test true true true true true\nRuntimeError 7 test true true true true true\ntrue true true\ntrue\nm\ntrue 4",
    ),
    (
        "let g=createGlobalObject();let R=g.RangeError;Promise.resolve({toString(){gc();return 'msg'}}).then(R).then(e=>print(e instanceof R,e instanceof Error,e.message));
         let o={get cause(){return {id:7}}};let a=Error({toString(){gc();return 'x'}},o);gc();print(a.cause.id);
         let p=new Proxy({cause:1},{has(){throw 'presence'},get(){throw 'read'}});try{Error('x',p)}catch(e){print(e)}
         let b=new Proxy({cause:3},{has(){return false},get(){throw 'unexpected'}});print(Object.hasOwn(Error('x',b),'cause'))",
        "7\npresence\nfalse\ntrue false msg",
    ),
    (
        "let list=['first',{cause:6}];let a=Error.apply(null,list);print(a.message,a.cause);
         let inherited=Object.create(Array.prototype);Object.defineProperty(inherited,'0',{get(){gc();print('prototype');return 'inherited'}});
         let items=new Array(2);Object.setPrototypeOf(items,inherited);Object.defineProperty(items,'1',{get(){print('own');return {cause:4}}});
         let e=TypeError.apply(null,items);print(e.message,e.cause);
         try{Iterator.prototype.every.call({},()=>true)}catch(e){print(e instanceof TypeError,e.message)}",
        "first 6\nprototype\nown\ninherited 4\ntrue undefined is not a function",
    ),
    (
        "let g=createGlobalObject(),A=g.AggregateError;class Many extends A{constructor(x){super(x,'many',{cause:4});this.target=new.target}}
         let m=new Many([1,2]);gc();print(m.target===Many,m instanceof Many,m instanceof A,m instanceof Error,m instanceof g.Error,Error.isError(m));
         print(m.message,m.cause,m.errors instanceof g.Array,m.errors instanceof Array,m.errors.join(),String(m));
         let p=Object.getOwnPropertyDescriptor(m,'errors');print(p.writable,p.enumerable,p.configurable);
         Promise.any([]).catch(e=>print(Error.isError(e),e instanceof AggregateError,e.errors.length))",
        "true true true false true true\nmany 4 true false 1,2 AggregateError: many\ntrue false true\ntrue true 0",
    ),
    (
        "let A=AggregateError,src={get [Symbol.iterator](){print('iterator');return function(){let i=0;return {get next(){print('next');return function(){gc();return {done:i===2,value:++i}}}}}}};
         let F=new Proxy(function(){},{get(t,k){print(k);return {}}});
         let m={toString(){print('message');return 'bad'}},o={get cause(){print('cause');return 7}};
         let e=Reflect.construct(A,[src,m,o],F);print(e.message,e.cause,e.errors.join(),Error.isError(e),e instanceof A);
         try{A(src,m,{get cause(){throw 5}})}catch(e){print(e)}
         try{A({[Symbol.iterator](){return {next(){throw 1},return(){print('wrong')}}}})}catch(e){print(e)}
         for(let v of [1,{},null])try{A(v)}catch(e){print(e.message)}",
        "prototype\nmessage\ncause\niterator\nnext\nbad 7 1,2 true false\nmessage\n5\n1\nType error\nType error\nnull is not an object (evaluating 'A(v)')",
    ),
    (
        "let S=SuppressedError,a={},b={};class D extends S{}let s=new D(a,b,{toString(){gc();return 'bad'}},{get cause(){throw 1}});
         print(S.length,Object.getPrototypeOf(S)===Error,s instanceof D,s instanceof S,Error.isError(s),s.error===a,s.suppressed===b,String(s));
         let x=S();print(Object.hasOwn(x,'error'),Object.hasOwn(x,'suppressed'),Object.hasOwn(x,'message'),Object.hasOwn(x,'cause'));
         for(let k of ['error','suppressed']){let d=Object.getOwnPropertyDescriptor(x,k);print(d.writable,d.enumerable,d.configurable)}
         let g=createGlobalObject();let v=Reflect.construct(S,[a,b,'ok'],g.Error);print(v instanceof g.Error,v.message,v.error===a);
         let C=AggregateError;AggregateError=S;print(new AggregateError(1,2).error,C('ab').errors.join())",
        "3 true true true true true true SuppressedError: bad\ntrue true false false\ntrue false true\ntrue false true\ntrue ok true\n1 a,b",
    ),
    (
        "let p=Error.prototype,s=p.toString,d=Object.getOwnPropertyDescriptor(p,'toString');print(Object.getOwnPropertyNames(p).join(),s.name,s.length,d.value===s,d.writable,d.enumerable,d.configurable);
         print(s===TypeError.prototype.toString,s instanceof Function,s.call({}),s.call({name:'',message:42}),s.apply({name:'x'},[]),s.call({name:null,message:false}));
         class E extends RangeError{toString(){return 'mine '+super.toString()}}
         let e=new E('no');print(e.toString(),String(e),Object.prototype.toString.call(e));
         try{s()}catch(e){print(e.name,e.message)}try{new s()}catch(e){print(e.name)}",
        "toString,name,message,constructor toString 0 true true false true\ntrue true Error 42 x null: false\nmine RangeError: no mine RangeError: no [object Error]\nTypeError Type error\nTypeError",
    ),
    (
        "let s=Error.prototype.toString;
         let x={get name(){print('name');return {[Symbol.toPrimitive](hint){gc();print(hint);return 'E'}}},get message(){print('message');return {toString(){print('text');return 'bad'}}}};
         print(s.call(x));let proxy=new Proxy({name:'X',message:'m'},{get(t,k){print(k);return t[k]}});
         print(Reflect.apply(s,proxy,[]));try{s.call({name:Symbol(),get message(){print('wrong')}})}catch(e){print(e.name)}
         let e=new Error();Object.defineProperty(e,'name',{get(){throw 'getter'}});print(Error.isError(e),Object.prototype.toString.call(e));try{String(e)}catch(x){print(x)}",
        "name\nstring\nmessage\ntext\nE: bad\nname\nmessage\nX: m\nTypeError\ntrue [object Error]\ngetter",
    ),
    (
        "let g=createGlobalObject(),s=g.Error.prototype.toString;print(s!==Error.prototype.toString,s instanceof g.Function,s.call(new TypeError('n')));
         try{s.call(1)}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}
         let t=new Error('x');t.name='';print(t.toString());delete t.name;Error.prototype.toString=()=> 'changed';print(t.toString(),String(t),s.call(t))",
        "true true TypeError: n\ntrue false\nx\nchanged changed Error: x",
    ),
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
fn error_frames_share_budget_and_stack() {
    use jsc_rs::interpreter::Error;
    let recursive =
        script("let m={toString(){return Error(m).message}};try{new Error(m)}catch(e){e.name}");
    assert!(matches!(
        recursive.execute_value(160),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(
        recursive.execute_value(300_000).unwrap().to_string(),
        "RangeError"
    );
    let iter = script(
        "new AggregateError({*[Symbol.iterator](){for(let i=0;i<16;i++)yield i}}).errors.length",
    );
    assert!(matches!(
        iter.execute_value(160),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(iter.execute(20_000).unwrap().get_u32(), Some(16));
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
    for &(source, _) in CASES {
        compare(source);
    }
}

fn compare(source: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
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

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn pinned_error_subclasses_and_iterator_close() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();

    // The pinned checkout groups Error with unrelated native constructors.
    // Run its declaration and prototype check independently.
    let misc = read("class-subclassing-misc.js");
    let class = misc
        .lines()
        .find(|s| s.starts_with("class E extends Error"))
        .unwrap();
    let check = &misc[misc.find("e = new E();").unwrap()..misc.find("n = new N(").unwrap()];
    compare(&format!("{class}\nvar e; {check}"));

    for name in [
        "stack-trace-error-subclasses.js",
        "iterator-helper-close-timing.js",
        "iterator-helpers-close-for-invalid-argument.js",
        "iterator-helpers-flatmap-close-iterator.js",
        "iterator-helpers-flatmap-close-iterator-on-throw.js",
        "iterator-helpers-some-every-find-close-iterator.js",
    ] {
        let source = read(name).replace("testLoopCount", "2");
        compare(&source);
    }
}
