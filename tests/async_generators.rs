// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser;
use std::process::Command;

const SYNTAX: &[(&str, bool)] = &[
    ("async function* f(){yield await 1;return yield* g()}", true),
    ("let f=async function* named(){yield;await 2}", true),
    ("({async *g(){yield this},async *[key](){yield* []}})", true),
    (
        "class C{async *f(){} static async *g(){} async *#p(){}}",
        true,
    ),
    (
        "async function* g(){function inner(yield,await){return yield+await}}",
        true,
    ),
    ("async function* f(await){}", false),
    ("async function* f(yield){}", false),
    ("async function* f(a=await 1){}", false),
    ("async function* f(a=yield 1){}", false),
    ("async function* f(){let yield}", false),
    ("async function* f(){let await}", false),
    ("async function* f(){await yield 2}", false),
    ("async function* f(){await (yield 2)}", true),
    ("async function* f(){yield\n* [1]}", false),
    ("class C{async *constructor(){}}", false),
    ("({async\n*g(){}})", false),
    ("(async function* yield(){})", false),
    ("(async function* await(){})", false),
    ("async function* f(){yield*;}", false),
];

fn valid(source: &str) -> bool {
    parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_ok()
}

#[test]
fn grammar() {
    for &(source, expected) in SYNTAX {
        assert_eq!(valid(source), expected, "{source}");
    }
    let source = "async function* f(){yield await 1}";
    let p = parser::parse(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(p.functions[0].is_async && p.functions[0].is_generator);
}

fn native(source: &str) -> String {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded wrapper");
    let output = Command::new("timeout")
        .arg("20s")
        .arg(shell)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{source}\n{output:?}"
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_grammar() {
    let mut probe = String::new();
    let mut expected = Vec::new();
    for &(source, _) in SYNTAX {
        probe.push_str(&format!(
            "try{{checkScriptSyntax({source:?});print(true)}}catch(e){{print(false)}}\n"
        ));
        expected.push(valid(source).to_string());
    }
    assert_eq!(native(&probe), expected.join("\n"));
}

const CORE: &[(&str, &str)] = &[
    (
        "let gate=Promise.withResolvers();
         function start(x){async function* work(){let z={x};await gate.promise;let f=yield z;gc();return f()+z.x}
         let it=work();it.next().then(r=>print(r.value.x));it.next(make(3)).then(r=>print(r.value,r.done))}
         function make(n){return ()=>n}start(8);
         let args=new Array(1200);for(let i=0;i<56;i++)make.apply(null,args);
         fullGC();gate.resolve(1);gc()",
        "8\n11 true",
    ),
    (
        "let gate=Promise.withResolvers();async function* g(){yield 1}
         function start(){let it=g();it.return(gate.promise).then(r=>print(r.value.x,r.done));
         it.next().then(r=>print(r.done));it.throw({x:3}).catch(e=>print(e.x))}
         start();fullGC();gate.resolve({x:7});gc()",
        "7 true\ntrue\n3",
    ),
    (
        "async function* g(){yield 'ok'}function* h(){yield 4}
         let i=g(),j=h();try{j.next.call(i)}catch(e){print(e.name)}
         let p=i.next.call(j);print(p instanceof Promise,j.next().value);
         p.catch(e=>print(e.name));i.next().then(r=>print(r.value))",
        "TypeError\ntrue 4\nTypeError\nok",
    ),
    (
        "async function* g(){try{yield 1}finally{try{yield 2}finally{await 0;throw 'last'}}}
         let it=g(),log=r=>print(r.value,r.done);
         it.next().then(log);it.return(7).then(log);it.next().catch(print);it.next().then(log)",
        "1 false\n2 false\nlast\nundefined true",
    ),
    (
        "async function* g(){yield 1}
         let i=g(),j=g();print(i!==j,i.next===j.next,Object.keys(i).length,i.throw.length,i.return.length);
         let identity=i[Symbol.asyncIterator];print(identity.length,identity.call(j)===j);
         let old=g.prototype;g.prototype={v:3};print(Object.getPrototypeOf(i)===old,g().v);
         g.prototype=null;g().next().then(r=>print(r.value,Object.keys(r).join(',')))",
        "true true 0 1 1\n0 true\ntrue 3\n1 value,done",
    ),
    (
        "async function* g(a=0){print('begin');try{let x=yield 1;print('sent',x);yield await 2;return 4}finally{print('close')}}
         let i=g();print(typeof i[Symbol.iterator],typeof i[Symbol.asyncIterator],i[Symbol.asyncIterator]()===i,i instanceof g);
         let tag=x=>x[Symbol.toStringTag];
         print(tag(i),tag(g),Object.getPrototypeOf(i)===g.prototype,i.next.name,i.next.length);
         let f=i.next;try{f.call({}).catch(e=>print(e.message))}catch(e){print('threw')}
         async function* h(x=(()=>{throw 3})()){}try{h()}catch(e){print('default',e)}
         let log=r=>print(r.value,r.done);i.next().then(log);i.next(7).then(log);i.next().then(log);i.next().then(log);Promise.resolve('peer').then(print);print('sync')",
        "undefined function true true\nAsyncGenerator AsyncGeneratorFunction true next 1\ndefault 3\nbegin\nsync\n|this| should be an async generator\nsent 7\npeer\n1 false\n2 false\nclose\n4 true\nundefined true",
    ),
    (
        "let f=async function* named(a,b=2){print('run',a,b);yield arguments[0];return b};
         let g=async function*(){yield 5};print(f.name,f.length,g.name);
         let it=f(3);print('ready');let p=it.next(1),q=it.next();
         print(p instanceof Promise,p!==q);p.then(r=>print(r.value));q.then(r=>print(r.value,r.done));
         try{new f()}catch(e){print(e.name)}",
        "named 1 g\nready\nrun 3 2\ntrue true\nTypeError\n3\n2 true",
    ),
    (
        "class B {v(){return this.x}}class C extends B{x=4;async *#run(n){yield super.v()+await n}run(){return this.#run(3)}static async *go(){yield this===C}}
         let o={x:8,async *[42](){yield this.x}};
         let log=r=>print(r.value);new C().run().next().then(log);C.go().next().then(log);o[42]().next().then(log)",
        "true\n8\n7",
    ),
    (
        "async function* g(){try{yield Promise.reject('a')}catch(e){yield e}try{await Promise.reject('b')}catch(e){yield e}throw 'c'}
         let it=g(),log=r=>print(r.value,r.done);it.next().then(log);it.next().then(log);it.next().catch(print);it.next().then(log);it.throw('d').catch(print)",
        "a false\nb false\nc\nundefined true\nd",
    ),
    (
        "async function* g(){try{yield 1} catch(e){yield 'caught'+e}finally{await 0;yield 'cleanup'}}
         let it=g(),log=r=>print(r.value,r.done);
         it.next().then(log);it.throw(2).then(log);it.return(Promise.resolve(7)).then(log);it.next().then(log);it.next().then(log)",
        "1 false\ncaught2 false\ncleanup false\n7 true\nundefined true",
    ),
    (
        "async function* g(){try{yield 1} catch(e){yield e;return 4}finally{print('finally')}}
         let i=g(),log=r=>print(r.value,r.done);i.next().then(log);i.return(Promise.reject(3)).then(log);i.next().then(log)",
        "1 false\n3 false\nfinally\n4 true",
    ),
    (
        "async function* g(){try{return Promise.reject('r')}catch(e){print('caught',e);return 6}finally{yield 3}}
         let i=g(),log=r=>print(r.value,r.done);i.next().then(log);i.next().then(log);print('sync')",
        "sync\ncaught r\n3 false\n6 true",
    ),
    (
        "async function* g(){try{print('wrong');yield 1}finally{print('wrong')}}
         let i=g(),log=r=>print(r.value,r.done);i.return({then(r){print('then');r(8)}}).then(log);i.next().then(log);i.throw(2).catch(print);i.return(Promise.reject(3)).catch(print);i.next().then(log);
         let j=g();j.throw('early').catch(print);j.next().then(log);print('sync')",
        "sync\nthen\nearly\nundefined true\n8 true\nundefined true\n2\n3\nundefined true",
    ),
    (
        "let gate=Promise.withResolvers();async function* g(){let n=await gate.promise;yield {get then(){print('getter');return r=>r(n)}};yield 2}
         let i=g();let a=i.next(),b=i.next();print('pending');drainMicrotasks();gate.resolve(9);gc();
         Promise.all([b,a]).then(v=>print(v[0].value,v[1].value));print('sync')",
        "pending\nsync\ngetter\n2 9",
    ),
    (
        "let second;async function* g(){second=it.next(9);let x=yield 'first';return x}
         let it=g(),log=r=>print(r.value,r.done);
         it.next().then(log);second.then(log);print('sync')",
        "sync\nfirst false\n9 true",
    ),
    (
        "async function* g(){yield 1;return 2}
         let it=g();let a=it.next();let b=it.next();let c=it.next();
         async function run(){print((await a).value,(await b).value,(await c).done)}run();fullGC()",
        "1 2 true",
    ),
];

const DELEGATION: &[(&str, &str)] = &[
    (
        "let gate=Promise.withResolvers();
         async function* inner(){try{yield 1}finally{print('inner')}}
         async function* outer(){try{yield* inner()}finally{print('outer')}}
         function start(){let i=outer();i.next().then(r=>print(r.value));i.return(gate.promise).then(r=>print(r.value.x));i.next().then(r=>print(r.done))}
         function make(x){return ()=>x}start();drainMicrotasks();
         let args=new Array(1200);for(let i=0;i<56;i++)make.apply(null,args);
         fullGC();gate.resolve({x:42});gc()",
        "1\ninner\nouter\n42\ntrue",
    ),
    (
        "async function* g(){yield* arguments;yield* new Uint8Array([4]);print(yield* 'a')}
         let i=g(Promise.resolve(1)),log=r=>print(r.value,r.done);
         i.next().then(log);i.next().then(log);i.next().then(log);i.next().then(log)",
        "1 false\n4 false\na false\nundefined\nundefined true",
    ),
    (
        "async function* g(){let a={get [Symbol.asyncIterator](){a=[3];return null},[Symbol.iterator](){return [2][Symbol.iterator]()}};
         yield* a}
         g().next().then(r=>print(r.value))",
        "2",
    ),
    (
        "async function* inner(n){try{let x=yield await n;yield x+1;return 8}finally{print('inside')}}
         async function* outer(){let y=yield* inner(2);return y+1}
         let it=outer(),log=r=>print(r.value,r.done);it.next().then(log);it.next(4).then(log);it.next().then(log);fullGC()",
        "2 false\n5 false\ninside\n9 true",
    ),
    (
        "async function* inner(){try{yield 1}finally{yield await 2;print('closed')}}
         async function* outer(){try{let x=yield* inner();print('result',x)}finally{print('outer')}}
         let it=outer(),log=r=>print(r.value,r.done);it.next().then(log);it.return(Promise.resolve(9)).then(log);it.next().then(log);fullGC()",
        "1 false\nclosed\n2 false\nresult 9\nouter\nundefined true",
    ),
    (
        "let p=Promise.resolve(42),i=0;
         let src={[Symbol.iterator](){throw 'bad'},[Symbol.asyncIterator](){print('open');return this},
         get next(){print('get');return function(v){print(this===src,arguments.length,v);
         return Promise.resolve({get done(){print('done');return i++>0},get value(){print('value');return p}})}}};
         async function* g(){let x=yield* src;print(x===p)}
         let it=g();it.next().then(r=>print(r.value===p));it.next(3).then(r=>print(r.done));print('now')",
        "open\nget\ntrue 1 undefined\nnow\ndone\nvalue\ntrue 1 3\ntrue\ndone\nvalue\ntrue\ntrue",
    ),
    (
        "let src={[Symbol.asyncIterator](){return this},next(){return {value:1}},
         throw(x){print('caught',x);return {value:2}},return(x){print('return',x);return Promise.resolve({done:true,value:3})}};
         async function* g(){try{yield* src}finally{print('done')}}
         let it=g(),log=r=>print(r.value,r.done);
         it.next().then(log);it.return(Promise.reject(6)).then(log);it.throw('t').then(log);it.return(Promise.resolve(7)).then(log)",
        "1 false\ncaught 6\ncaught t\n2 false\n2 false\nreturn 7\ndone\n3 true",
    ),
    (
        "let src={[Symbol.asyncIterator](){return this},next(){return {value:1}},
         return(){print('close',arguments.length);return Promise.resolve(3)}};
         async function* g(){try{yield* src}catch(e){print(e.name,e.message);yield 4}}
         let it=g();it.next();it.throw(2).then(r=>print(r.value));print('now')",
        "now\nclose 0\nTypeError Iterator result interface is not an object.\n4",
    ),
    (
        "let src={[Symbol.asyncIterator](){return this},next(){return {value:1}},
         return(){print('close',arguments.length);return {}}};
         async function* g(){yield* src}
         let it=g();it.next();it.throw(2).catch(e=>print(e.name,e.message));print('now')",
        "now\nclose 0\nTypeError The iterator, to which yield* delegated iteration, does not have a 'throw' method.",
    ),
    (
        "async function* g(){try{yield* {[Symbol.asyncIterator](){return this},next(){return Promise.reject(7)}}}catch(e){yield e}
         try{yield* {[Symbol.asyncIterator](){return this},next(){return 1}}}catch(e){print(e.name)}
         try{yield* {[Symbol.asyncIterator]:3,[Symbol.iterator](){print('bad')}}}catch(e){print(e.name)}}
         let i=g();i.next().then(r=>print(r.value));i.next().then(r=>print(r.done))",
        "7\nTypeError\nTypeError\ntrue",
    ),
    (
        "async function* g(){yield* [Promise.resolve(1),2];yield* 'ab';yield* new Set([5]);return 6}
         let i=g(),log=r=>print(r.value,r.done);for(let k=0;k<6;k++)i.next().then(log);
         Promise.resolve().then(()=>print('a')).then(()=>print('b')).then(()=>print('c'));gc()",
        "a\nb\n1 false\nc\n2 false\na false\nb false\n5 false\n6 true",
    ),
    (
        "function* inner(){try{let y=yield Promise.resolve(1);yield y}finally{print('inner');yield 4}}
         async function* g(){return yield* inner()}
         let it=g(),log=r=>print(r.value,r.done);it.next().then(log);it.next(8).then(log);
         it.return(2).then(log);it.next().then(log);fullGC()",
        "1 false\n8 false\ninner\n4 false\n2 true",
    ),
    (
        "let src={[Symbol.iterator](){return this},next(){return {value:Promise.reject('bad')}},
         return(){print('close');throw 'ignore'}};
         async function* g(){try{yield* src}catch(e){print('error',e);yield 2}}
         g().next().then(r=>print(r.value));Promise.resolve().then(()=>print('tick'));print('now')",
        "now\nclose\ntick\nerror bad\n2",
    ),
    (
        "let src={[Symbol.iterator](){return this},next(){throw 12}};
         async function* g(){try{yield* src}catch(e){print('caught',e)}}
         g().next().then(r=>print(r.done));print('sync');Promise.resolve().then(()=>print('tick'))",
        "sync\ncaught 12\ntick\ntrue",
    ),
    (
        "async function* g(){try{yield* [1,2]}catch(e){print(e.name,e.message)}}
         let it=g();it.next();it.throw(3).then(r=>print(r.done))",
        "TypeError Iterator does not provide a throw method.\ntrue",
    ),
    (
        "async function* g(){try{yield* { [Symbol.asyncIterator](){return this},next(){return {value:1}} }}
         finally{print('finally')}}
         let i=g();i.next().then(r=>print(r.value));i.return(2).then(r=>print(r.value,r.done));print('sync')",
        "sync\n1\nfinally\n2 true",
    ),
    (
        "function* inner(){try{yield 1}catch(e){yield e+2;return Promise.resolve(6)}}
         async function* outer(){let v=yield* inner();print(v);return v+1}
         let i=outer(),log=r=>print(r.value,r.done);i.next().then(log);i.throw(3).then(log);i.next().then(log)",
        "1 false\n5 false\n6\n7 true",
    ),
];

#[test]
fn delegation() {
    for &(source, expected) in DELEGATION {
        assert_eq!(output(source), expected, "{source}")
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_delegation() {
    for &(source, _) in DELEGATION {
        assert_eq!(output(source), native(source), "{source}")
    }
}

fn script(source: &str) -> jsc_rs::compiler::Script {
    jsc_rs::compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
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
        .unwrap_or_else(|e| match e {
            jsc_rs::interpreter::Error::Thrown { offset, value } => {
                panic!("{source}\n{lines:?} at {offset}: {value}")
            }
            error => panic!("{source}\n{lines:?} {error:?}"),
        });
    lines.join("\n")
}

#[test]
fn requests() {
    for &(source, expected) in CORE {
        assert_eq!(output(source), expected, "{source}")
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_requests() {
    for &(source, _) in CORE {
        assert_eq!(output(source), native(source), "{source}")
    }
}

#[test]
fn shared_budget() {
    use jsc_rs::interpreter::Error;
    let code = script(
        "async function* g(){try{for(let i=0;i<16;i++)yield await i}finally{await 1}}
    let it=g();for(let i=0;i<18;i++)it.next();print(1);42",
    );
    let mut queued = false;
    let result = code.execute_value_with_output(560, |_| queued = true);
    assert!(queued);
    assert!(matches!(result, Err(Error::BudgetExceeded(_))));
    assert_eq!(code.execute(10000).unwrap().get_u32(), Some(42));
}

#[test]
fn delegation_budget() {
    use jsc_rs::interpreter::Error;
    let code = script(
        "async function* inner(){yield* [1,2,3,4,5]}
         async function* outer(){yield* inner()}
         let i=outer();for(let n=0;n<6;n++)i.next();print(1);23",
    );
    let mut queued = false;
    let result = code.execute_value_with_output(350, |_| queued = true);
    assert!(queued);
    assert!(matches!(result, Err(Error::BudgetExceeded(_))));
    assert_eq!(code.execute(10000).unwrap().get_u32(), Some(23));
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_exclusion() {
    use jsc_rs::baseline::{
        CompileError, RefusalReason, compile_script_function,
        execute_script_with_baseline_and_output,
    };
    let code = script("async function* g(){yield 8}g().next().then(r=>print(r.value));17");
    assert!(matches!(
        compile_script_function(&code, 0),
        Err(CompileError::Refused(
            RefusalReason::UnsupportedFunctionKind("async generator")
        ))
    ));
    let mut out = Vec::new();
    let run =
        execute_script_with_baseline_and_output(&code, 10000, |args| out.push(args[0].to_number()))
            .unwrap();
    assert_eq!(out, [8.]);
    assert_eq!(run.value.to_number(), 17.);
}
