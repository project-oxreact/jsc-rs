// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{Script, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("let a=createGlobalObject(), b=a.createGlobalObject();
      print(typeof createGlobalObject,createGlobalObject.length,a!==b,a!==globalThis,a.globalThis===a,b.globalThis===b);
      a.x=42; b.y=a; gc();print(b.y===a,b.y.x,b.x,globalThis.x,a.Array!==Array,a.Array!==b.Array)",
     "function 0 true true true true\ntrue 42 undefined undefined true true"),
    ("const make=globalThis.createGlobalObject;const a=make();print(make===createGlobalObject,typeof a.eval);
      try{new createGlobalObject()}catch(e){print(e.name)}", "true function\nTypeError"),
    (
        "let a=createGlobalObject(), b=createGlobalObject(); let secret=5;var count=3;
         a.eval('var count=41; let secret=7; function next(){return ++count+secret}');
         b.eval('var count=2');gc();
         print(a.count,a.eval('typeof secret'),a.next(),a.count,b.count,count,secret);
         print(a.eval('this')===a,a.eval('globalThis')===a,a.eval('var count;count'));
         print(a.eval('typeof next'),typeof next,a.eval('typeof missing'))",
        "41 undefined 49 42 2 3 5\ntrue true 42\nfunction undefined undefined",
    ),
    (
        "let a=createGlobalObject(), b=createGlobalObject();
         let code='let privateValue=1; var n=20; ()=>++privateValue + ++n';
         let f=a.eval(code),g=b.eval(code);gc();
         print(f(),f(),g(),a.n,b.n);print(a.eval('typeof privateValue'));
         a.eval('globalThis.keep=()=>++n');gc();print(a.keep(),a.n)",
        "23 25 23 22 21\nundefined\n23 23",
    ),
    (
        "let a=createGlobalObject();let x=1;a.x=10;
         let run=a.eval;function test(eval){let x=99;return eval('++x')}
         print(test(run),x,a.x,run('x')); a.outer=eval;
         print(a.eval('outer(\"++x\")'),x,a.x);
         print(a.eval('eval(\"++x\")'),a.x);
         let f=a.Function('return [this===globalThis,++x]');print(f().join(),a.x,x)",
        "11 1 11 11\n2 2 11\n12 12\ntrue,13 13 2",
    ),
    (
        "let a=createGlobalObject();let shared={n:3};a.input=shared;
         print(a.eval('input')===shared,a.eval(shared)===shared);
         let read=a.eval('(function(){return this})');print(read()===a,read.call(shared)===shared);
         let o=a.eval('({get v(){return globalThis},set v(x){globalThis.input=x}})');
         print(o.v===a);o.v=globalThis; print(a.input===globalThis);
         try{a.eval('throw input')}catch(e){print(e===globalThis)}",
        "true true\ntrue true\ntrue\ntrue\ntrue",
    ),
    (
        "let a=createGlobalObject(); a.eval('\"use strict\";var hidden=2');print(a.hidden);
         try{a.eval('1+')}catch(e){print(e.name)}
         try{a.eval('missing')}catch(e){print(e.name)}
         try{a.eval('throw 41')}catch(e){print(e+1)}
         print(a.eval('1+2'),globalThis!==a)",
        "undefined\nSyntaxError\nReferenceError\n42\n3 true",
    ),
    (
        "let g=createGlobalObject(), x=g.eval('({})'), y=g.eval('[1,2]'), f=g.eval('(function F(){this.x=3})');
         print(Object.getPrototypeOf(g)===g.Object.prototype,g.Object.getPrototypeOf(x)===g.Object.prototype);
         print(x.constructor===g.Object,x instanceof g.Object,x instanceof Object);
         print(y.constructor===g.Array,y instanceof g.Array,y instanceof Array,Array.isArray(y),g.Array.isArray([]));
         print(f instanceof g.Function,f instanceof Function,f.constructor===g.Function);
         let z=new f();print(z instanceof f,z instanceof g.Object,z instanceof Object,z.x);
         print(Object.getPrototypeOf(g.Array)===g.Function.prototype,g.eval instanceof g.Function)",
        "true true\ntrue true false\ntrue true false true true\ntrue false true\ntrue true false 3\ntrue true",
    ),
    (
        "let a=createGlobalObject();let x=new a.Object();let y=a.Array(1,2);
         a.Object.prototype.privateMarker=1;a.Array.prototype.mark=2;gc();
         print(x.privateMarker,y.mark,y.privateMarker,({}).privateMarker,[].mark);
         print(a.Object(x)===x, a.Object.keys({a:1}) instanceof a.Array);
         print(a.Object.prototype.constructor===a.Object, a.Object!==Object)",
        "1 2 1 undefined undefined\ntrue true\ntrue true",
    ),
    (
        "let a=createGlobalObject();let e=new a.TypeError('oops');
         print(e instanceof a.Error,e instanceof a.TypeError,e instanceof Error,e.constructor===a.TypeError,e.message);
         print(a.TypeError instanceof a.Function,Object.getPrototypeOf(a.TypeError)===a.Error);
         try{a.eval('1+')}catch(e){print(e instanceof a.SyntaxError,e instanceof SyntaxError)}
         try{a.eval('null.x')}catch(e){print(e instanceof a.TypeError,e instanceof TypeError)}
         a.fail=()=>{throw new RangeError()};try{a.eval('fail()')}catch(e){print(e instanceof RangeError,e instanceof a.Error)}",
        "true true false true oops\ntrue true\ntrue false\ntrue false\ntrue false",
    ),
    (
        "const g=createGlobalObject();
         let n=new g.Number(5),s=new g.String('ok'),b=new g.Boolean(true),r=new g.RegExp('x');
         print(n instanceof g.Number,n instanceof Number,s.constructor===g.String,b.constructor===g.Boolean,r instanceof g.RegExp,r instanceof RegExp);
         print(g.Symbol!==Symbol,g.Symbol.iterator===Symbol.iterator,g.Symbol.for('x')===Symbol.for('x'));
         let a=new g.Map(), c=new g.Set();a.set(c,g);print(a.get(c)===g, a instanceof g.Map, c instanceof g.Set,a instanceof Map)",
        "true false true true true false\ntrue true true\ntrue true true false",
    ),
    (
        "let a=createGlobalObject();class X extends a.Array{} let x=new X(1,2);
         print(x instanceof X,x instanceof a.Array,x instanceof Array,Array.isArray(x),x.join())",
        "true true false true 1,2",
    ),
    (
        "let g=createGlobalObject();g.x=40;
         let f=g.eval('async function add(n){await 0;gc();return {n:n+x,owner:globalThis}} add');
         let p=f(2);print(p instanceof g.Promise,p instanceof Promise);
         let q=p.then(v=>print(v.n,v.owner===g,v instanceof g.Object,this===globalThis));
         print(q instanceof g.Promise,q instanceof Promise);gc();print('sync')",
        "true false\ntrue false\nsync\n42 true true true",
    ),
    (
        "let g=createGlobalObject();g.x=20;
         let p=g.Promise.resolve(2);print(p instanceof g.Promise, g.Promise.resolve(p)===p);
         let q=Promise.resolve(p);print(q!==p,q instanceof Promise);
         let read=g.eval('n=>{gc();print(n+x);return globalThis}');
         q.then(read).then(o=>print(o===g));Promise.resolve(0).then(()=>print('tick'));gc()",
        "true true\ntrue true\ntick\n22\ntrue",
    ),
    (
        "let g=createGlobalObject();g.p=Promise.resolve(4);
         let p=g.eval('(async()=>{print(1);let v=await p;print(3,v);throw new TypeError()})()');
         Promise.resolve().then(()=>print(2));p.catch(e=>print(e instanceof g.TypeError,e instanceof TypeError));gc()",
        "1\n2\n3 4\ntrue false",
    ),
    (
        "let g=createGlobalObject();let p=new g.Promise(resolve=>resolve({}));
         print(p instanceof g.Promise,p instanceof Promise);
         p.then(o=>print(o instanceof Object,o instanceof g.Object));
         let q=g.Promise.all([1,2]);q.then(v=>print(v instanceof g.Array,v.join()));gc()",
        "true false\ntrue false\ntrue 1,2",
    ),
    (
        "let g=createGlobalObject();let a=Promise.resolve(1);a.constructor={[Symbol.species]:g.Promise};
         let b=a.then(n=>n+1);print(b instanceof g.Promise,b instanceof Promise);b.then(print);gc()",
        "true false\n2",
    ),

    (
        "let g=createGlobalObject();
         let it=g.eval('(function*(){yield globalThis;return {}})()');
         let first=it.next();gc();let end=it.next();print(first.value===g,first instanceof g.Object,end.value instanceof g.Object);
         let asyncIt=g.eval('(async function*(){await 0;yield globalThis})()');
         let next=asyncIt.next();print(next instanceof g.Promise);
         next.then(r=>print(r.value===g,r instanceof g.Object));gc()",
        "true true true\ntrue\ntrue true",
    ),
    (
        "let g=createGlobalObject();let p=g.Promise.resolve(2);
         Object.defineProperty(p,'constructor',{get(){gc();return undefined}});
         let q=p.then(n=>n*2);print(q instanceof g.Promise);q.then(print);gc()",
        "true\n4",
    ),
    (
        "let g=createGlobalObject();let C=g.eval('(function C(){})');C.prototype=4;
         function F(){this.target=new.target}
         let o=Reflect.construct(F,[],C);let a=Reflect.construct(Array,[],C);
         print(o.target===C,o instanceof g.Object,o instanceof Object,a instanceof g.Array);
         print(Reflect.construct(Number,[5],C) instanceof g.Number)",
        "true true false true\ntrue",
    ),
    (
        "let g=createGlobalObject();/(a)/.test('a');g.eval('/(b)/.test(\"b\")');
         print(RegExp.$1,g.RegExp.$1);g.RegExp.input='other';gc();
         print(RegExp.input,g.eval('RegExp.input'))",
        "a b\na other",
    ),
    (
        "let g=createGlobalObject();let h=g.eval('createGlobalObject()');
         g.x=1;h.x=2;g.h=h;h.g=g;
         let f=g.eval('let x=10;()=>[++x,h.eval(\"++x\"),globalThis.x].join()');
         gc();print(f(),h.x);gc();print(f(),g.x,h.g===g)",
        "11,3,1 3\n12,4,1 1 true",
    ),
    (
        "const other=createGlobalObject(), s=Symbol('x'), o={[s]:1};
         const local=Object.getOwnPropertySymbols;
         Object.getOwnPropertySymbols=other.Object.getOwnPropertySymbols;
         function read(o){return Object.getOwnPropertySymbols(o)}
         let a=read(o);gc();
         print(a[0]===s,Object.getPrototypeOf(a)===other.Array.prototype,a instanceof Array);
         let b=Object.getOwnPropertySymbols((Object.getOwnPropertySymbols=local,o));
         print(b instanceof other.Array,read(o) instanceof Array);
         Object.getOwnPropertySymbols=function(v){return this===Object && v===o};
         print(read(o))",
        "true true false\ntrue true\ntrue",
    ),
    (
        "const g=createGlobalObject();Object.getOwnPropertySymbols=g.Object.getOwnPropertySymbols;
         try{Object['getOwnPropertySymbols'](null)}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}",
        "true false",
    ),
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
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
fn realm_cases() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn shared_limits_and_fresh_executions() {
    let run = script(
        "if(globalThis.previous)throw 1;let g=createGlobalObject();globalThis.previous=g;g.eval('var x=0;for(let i=0;i<100;i++)++x');g.x",
    );
    for _ in 0..2 {
        assert!(matches!(
            run.execute_value(1_000),
            Err(Error::BudgetExceeded(_))
        ));
        assert_eq!(run.execute_value(30_000).unwrap().to_string(), "100");
    }
    let jobs = script(
        "const g=createGlobalObject();g.eval('Promise.resolve().then(()=>{for(let i=0;i<100;i++)globalThis.x=i})')",
    );
    assert!(matches!(
        jobs.execute_value(1_000),
        Err(Error::BudgetExceeded(_))
    ));
    assert!(jobs.execute_value(30_000).is_ok());

    let depth = "let g=createGlobalObject();
        function here(n){return n?g.there(n-1):1}
        g.here=here;g.eval('function there(n){return n?here(n-1):1}');
        try{here(270)}catch(e){print(e.name)}print(here(4))";
    assert_eq!(output(depth), "RangeError\n1");
}

#[test]
fn globals_expose_no_host_io_and_refuse_unsupported_construction() {
    assert_eq!(
        output(
            "let g=createGlobalObject();
        print(typeof g.load,typeof g.run,typeof g.fetch,typeof g.readFile,typeof g.process);
        print(g.eval('typeof load'),g.eval('typeof fetch'))"
        ),
        "undefined undefined undefined undefined undefined\nundefined undefined"
    );
    assert!(matches!(
        script("let g=createGlobalObject();new g.Map([[1,2]])").execute_value(10_000),
        Err(Error::Unsupported { .. })
    ));
}

#[test]
fn creation_is_bounded() {
    assert!(matches!(
        script("createGlobalObject()").execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
    assert!(matches!(
        script("for(let i=0;i<32;i++)createGlobalObject()").execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "shell global limit",
            ..
        })
    ));
}

fn compare(source: &str) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    let native = Command::new("timeout")
        .arg("15s")
        .arg(shell)
        .arg("-e")
        .arg(source)
        .output()
        .unwrap();
    assert!(native.status.success(), "{source} {native:?}");
    assert_eq!(
        String::from_utf8(native.stdout).unwrap().trim_end(),
        output(source),
        "{source}"
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_realms() {
    for &(source, _) in CASES {
        compare(source);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, bounded NATIVE_JSC and timeout"]
fn pinned_foreign_get_own_property_symbols() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let path = root.join("JSTests/stress/dfg-object-get-own-property-symbols-cross-realm.js");
    let source = std::fs::read_to_string(path).unwrap();
    // Keep the upstream body intact and bound the stress harness on both VMs.
    compare(&format!("const testLoopCount=4;\n{source}"));
}
