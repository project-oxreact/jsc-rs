// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "try{Symbol(1)()}catch(e){print(e instanceof TypeError,e.name,String(e),' '+e)}",
        "true TypeError TypeError: Symbol(1) is not a function. (In 'Symbol(1)()', 'Symbol(1)' is a Symbol)  TypeError: Symbol(1) is not a function. (In 'Symbol(1)()', 'Symbol(1)' is a Symbol)",
    ),
    (
        "let s=Symbol(1);try{s (3)}catch(e){print(e.message)}try{new (Symbol(1))()}catch(e){print(String(e))}try{({s}).s?.()}catch(e){print(e.message)}",
        "s  is not a function. (In 's (3)', 's ' is a Symbol)\nTypeError: Symbol(1) is not a constructor (evaluating 'new (Symbol(1))()')\n({s}).s is not a function. (In '({s}).s?.()', '({s}).s' is a Symbol)",
    ),
    (
        "let v=null;try{v.foo()}catch(e){print(String(e))}try{v['bar']}catch(e){print(String(e))}try{throw Symbol(1)}catch(e){print(typeof e,String(e))}",
        "TypeError: null is not an object (evaluating 'v.foo')\nTypeError: null is not an object (evaluating 'v['bar']')\nsymbol Symbol(1)",
    ),
    (
        "class X{};for(let v of [new X(),new TypeError(),new Map(),new Uint8Array(1),new Proxy([],{get(){throw 1}}),/x/,Object(Symbol()),{get constructor(){throw 2},toString(){throw 3}}]){try{v()}catch(e){print(e.message.split('instance of ')[1])}try{new v()}catch(e){print(e.message.split(' ')[0])}}",
        "X)\nX\nTypeError)\nTypeError\nMap)\nMap\nUint8Array)\nUint8Array\nProxyObject)\nProxyObject\nRegExp)\nRegExp\nSymbol)\nSymbol\nObject)\nObject",
    ),
    (
        "function inlined(){throw new Error('sort')}function test(){[2,1].sort(inlined)}try{test()}catch(e){print(e.stack)}Error.stackTraceLimit=2;try{test()}catch(e){print(e.stack)}",
        "inlined@[Command Line]:1:35\nsort@[native code]\ntest@[Command Line]:1:70\nglobal code@[Command Line]:1:88\ninlined@[Command Line]:1:35\nsort@[native code]",
    ),
    (
        "function bad(){let v=0;v()}\nfunction caller(){try{bad()}catch(e){print(e.stack,e.line,e.column,e.sourceURL);return e}}\nlet err=caller();gc();print(Object.getOwnPropertyNames(err).join());let d=Object.getOwnPropertyDescriptor(err,'stack');print(d.writable,d.enumerable,d.configurable);",
        "bad@[Command Line]:1:25\ncaller@[Command Line]:2:26\nglobal code@[Command Line]:3:15 1 25 [Command Line]\nmessage,line,column,sourceURL,stack\ntrue false true",
    ),
    (
        "function original(){let x=1;new x()}function again(){try{original()}catch(e){let old=e.stack;try{throw e}finally{print(e.stack===old);e.stack='saved'}}}try{again()}catch(e){print(e.stack);delete e.stack;try{throw e}catch(t){print(t===e,Object.hasOwn(t,'stack'))}}let o={};try{throw o}catch(e){print(e===o,Object.hasOwn(o,'stack'))}",
        "true\nsaved\ntrue false\ntrue false",
    ),
    (
        "function bad(){let x=0;x()}for(let limit of [0,1,2]){Error.stackTraceLimit=limit;try{bad()}catch(e){print(typeof e.stack,e.stack&&e.stack.split('@').length,Object.hasOwn(e,'line'))}}let g=createGlobalObject();g.Error.stackTraceLimit=0;try{g.Object.keys(null)}catch(e){print(e instanceof g.TypeError,typeof e.stack)}",
        "undefined undefined false\nstring 2 true\nstring 3 true\ntrue undefined",
    ),
    (
        "function p(f){try{f()}catch(e){print(e.name,e.line,e.column)}}\np(()=>{let v=0;v  ()})\np(()=>{let z=null;z  .foo})\np(()=>{let z=null;z.a=3})\np(()=>{let z=Symbol();z   + 2})\np(()=>{throw new Error})\np(()=>{throw Error('a')})\np(()=>{let x=()=>null;x()()})\np(()=>{missingVariable})\np(()=>{let z;new z ()})\np(()=>{let z=0;1 instanceof z})\np(()=>{let z=0;'a' in z})\np(()=>{let z=0;1n/0n})\np(()=>{let z=0;+Symbol()})\np(()=>{let z=0;const c=1;c=2})\neval('')",
        "TypeError 2 17\nTypeError 3 22\nTypeError 4 20\nTypeError 5 23\nError 6 14\nError 7 19\nTypeError 8 26\nReferenceError 9 23\nTypeError 10 19\nTypeError 11 29\nTypeError 12 23\nRangeError 13 16\nTypeError 14 16\nTypeError 15 27",
    ),
    (
        "function deep(){let x=null;\r\n'🙃';x.y}\u{2028}function outer(){try{deep()}catch(e){throw e}}\ntry{outer()}catch(e){print(e.stack)}",
        "deep@[Command Line]:2:7\nouter@[Command Line]:3:26\nglobal code@[Command Line]:4:10",
    ),
    (
        "function p(f){try{f()}catch(e){print(e.line,e.column,e.sourceURL,e.stack)}}\np(()=>{eval('function boom(){null.x}boom()')})\np(()=>{eval('throw Error()')})\np(()=>{(0,eval)('missing()')})\np(()=>{Function('null.x')()})\np(()=>{try{eval('let =')}catch(e){throw e}})",
        "1 21 undefined boom@\neval code@\neval@[native code]\n@[Command Line]:2:12\np@[Command Line]:1:20\nglobal code@[Command Line]:2:2\n1 12 undefined eval code@\neval@[native code]\n@[Command Line]:3:12\np@[Command Line]:1:20\nglobal code@[Command Line]:3:2\n1 8 undefined eval code@\neval@[native code]\n@[Command Line]:4:16\np@[Command Line]:1:20\nglobal code@[Command Line]:4:2\n3 5 undefined anonymous@\n@[Command Line]:5:26\np@[Command Line]:1:20\nglobal code@[Command Line]:5:2\n6 16 [Command Line] eval@[native code]\n@[Command Line]:6:16\np@[Command Line]:1:20\nglobal code@[Command Line]:6:2",
    ),
    (
        "let g=createGlobalObject();g.Error.stackTraceLimit=1;try{g.Object.keys(null)}catch(e){print(e instanceof g.TypeError,e.stack,e.line,e.column,e.sourceURL)}try{g.eval('null.x')}catch(e){print(e instanceof g.TypeError,e.stack,e.line,e.column,e.sourceURL)}",
        "true keys@[native code] 0 0 undefined\ntrue eval code@ 1 5 undefined",
    ),
    (
        "function p(f){try{f()}catch(e){print(e.name,e.stack.split('\\n')[0])}}\np(()=>JSON.parse('{'));p(()=>decodeURIComponent('%'));p(()=>Reflect.construct(Symbol,[]));p(()=>Reflect.construct(BigInt,[]));p(()=>{let x=Object.keys;x(null)})",
        "SyntaxError parse@[native code]\nURIError decodeURIComponent@[native code]\nTypeError Symbol@[native code]\nTypeError BigInt@[native code]\nTypeError keys@[native code]",
    ),
    (
        "function* gen(){yield 1;null.a}let it=gen();it.next();gc();try{it.next()}catch(e){print(e.stack)}",
        "gen@[Command Line]:1:29\nglobal code@[Command Line]:1:71",
    ),
    (
        "async function inner(){await 1;gc();null.foo}\nasync function mid(){return await inner()}\nasync function outer(){await mid()}\nouter().catch(e=>print(e.stack))",
        "inner@[Command Line]:1:41\nasync mid@[Command Line]:2:40\nasync outer@[Command Line]:3:33",
    ),
    (
        "async function f(){await 1;throw Error()}let w=f();async function a(){await w}async function b(){await w}a().catch(e=>print(e.stack));b().catch(e=>print(e.stack))",
        "f@[Command Line]:1:39\nasync b@[Command Line]:1:105\nf@[Command Line]:1:39\nasync b@[Command Line]:1:105",
    ),
    (
        "Error.stackTraceLimit=2;async function f(){await 0;throw Error()}\nasync function b(){try{await f()}finally{gc()}}\nasync function c(){await b()}c().catch(e=>print(e.stack))",
        "f@[Command Line]:1:63\nasync b@[Command Line]:2:31\nasync c@[Command Line]:3:27",
    ),
    (
        "async function* gen(){yield 1;await 1;null.y}let it=gen();it.next();it.next().catch(e=>print(e.stack))",
        "gen@[Command Line]:1:43",
    ),
    (
        "function* gen(){try{yield 1}finally{let v=0;v()}}let it=gen();it.next();try{it.return()}catch(e){print(e.stack)}",
        "gen@[Command Line]:1:46\nglobal code@[Command Line]:1:86",
    ),
    (
        "async function f(){await 1;throw Error()}async function r(){return f()}r().catch(e=>print(e.stack))",
        "f@[Command Line]:1:39",
    ),
    (
        "async function inner(){await 0;null.a}\nasync function outer(){await Promise.all([inner()])}\nouter().catch(e=>print(e.stack))",
        "inner@[Command Line]:1:36\nasync outer@[Command Line]:2:41",
    ),
    (
        "async function inner(){await 0;null.a}\nasync function outer(){await Promise.race([inner()])}\nouter().catch(e=>print(e.stack))",
        "inner@[Command Line]:1:36\nasync outer@[Command Line]:2:42",
    ),
    (
        "Error.stackTraceLimit=1;async function inner(){await 0;null.a}\nasync function outer(){await inner()}\nouter().catch(e=>print(e.stack))",
        "inner@[Command Line]:1:60\nasync outer@[Command Line]:2:35",
    ),
    (
        "async function inner(){await 0;null.a}\nasync function outer(){await inner().then(x=>x)}\nouter().catch(e=>print(e.stack))",
        "inner@[Command Line]:1:36",
    ),
    (
        "async function inner(){await 0;null.a}\nasync function outer(){let a=await Promise.allSettled([inner()]);print(a[0].reason.stack)}\nouter()",
        "inner@[Command Line]:1:36\nasync outer@[Command Line]:2:54",
    ),
    (
        "async function inner(){await 0;null.a}\nasync function outer(){await Promise.any([inner()])}\nouter().catch(e=>print(e.errors[0].stack))",
        "inner@[Command Line]:1:36\nasync outer@[Command Line]:2:41",
    ),
    (
        "async function f(){let t={};await 0;Error.captureStackTrace(t);print(t.stack)}async function g(){await f()}g()",
        "f@[Command Line]:1:60\nasync g@[Command Line]:1:105",
    ),
    (
        "Error.stackTraceLimit=Infinity;async function leaf(){await 0;gc();print(Error().stack.split('\\n').map(s=>s.split('@')[0]).join())}async function a(){await 0;await Promise.all([leaf(),promise])}let promise=a()",
        "leaf,async a",
    ),
    (
        "function p(f){try{f()}catch(e){print(e.column,e.message)}}\np(()=>{let a=null,k='x';a[k]=5})\np(()=>{let a;delete a.y})\np(()=>{let v=Symbol('hello');(v)()})\np(()=>{let v=Symbol('hello');(v())})",
        "26 null is not an object (evaluating 'a[k]=5')\n24 undefined is not an object (evaluating 'delete a.y')\n33 (v) is not a function. (In '(v)()', '(v)' is a Symbol)\n32 v is not a function. (In 'v()', 'v' is a Symbol)",
    ),
    (
        "let x=()=>null.f,o={f(){null.x}};for(let f of [x,o.f])try{f()}catch(e){print(e.stack.split('@')[0])}",
        "x\nf",
    ),
    (
        "function p(f){try{f()}catch(e){print(e.name,e.message,e.line,e.column,e.stack.split('\\n')[0])}}\np(()=>Function(\"let =\"))\np(()=>Function(\"x\",\"return )\"))\np(()=>Function(\"if(\"))\np(()=>Function(\"let ;\\nlet q = ;\"))\np(()=>eval(\"let =\"))\np(()=>eval(\"throw\"))\np(()=>eval(\"let x = ;\"))\np(()=>eval(\")\"))",
        "SyntaxError Unexpected token '}' 4 15 Function@[native code]\nSyntaxError Unexpected token ')' 3 15 Function@[native code]\nSyntaxError Unexpected token '}' 4 15 Function@[native code]\nSyntaxError Unexpected token ';' 4 15 Function@[native code]\nSyntaxError Unexpected end of script 6 11 eval@[native code]\nSyntaxError Cannot have a newline after 'throw'. 7 11 eval@[native code]\nSyntaxError Unexpected token ';' 8 11 eval@[native code]\nSyntaxError Unexpected token ')' 9 11 eval@[native code]",
    ),
    (
        "Error.stackTraceLimit=0;try{Function('let x =')}catch(e){print(e.line,e.column,e.stack)}try{eval('let x =')}catch(e){print(e.line,e.column,e.stack)}",
        "4 undefined undefined\nundefined undefined undefined",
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
fn vm_exceptions() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_vm_exceptions() {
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
fn native_sort_inline_stack() {
    let root = std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE");
    let path =
        std::path::PathBuf::from(root).join("JSTests/stress/array-sort-inline-stack-trace.js");
    let source = std::fs::read_to_string(path).unwrap();
    assert_eq!(source.matches("testLoopCount").count(), 1);
    // Reach the same exception through several comparator calls in both VMs.
    compare(&source.replace("testLoopCount", "12"));
}

#[test]
fn implicit_capture_charges_the_execution_budget() {
    use jsc_rs::interpreter::Error;
    let run = |limit| {
        script(&format!(
            "Error.stackTraceLimit={limit};function f(n){{if(n)return f(n-1);let x=0;x()}}try{{f(6)}}catch(e){{e.name}}"
        ))
    };
    let plain = run(0);
    let traced = run(8);
    let mut low = 0;
    let mut high = 2048;
    while low + 1 < high {
        let mid = (low + high) / 2;
        match plain.execute_value(mid) {
            Err(Error::BudgetExceeded(_)) => low = mid,
            result => {
                assert_eq!(result.unwrap().to_string(), "TypeError");
                high = mid;
            }
        }
    }
    assert!(matches!(
        traced.execute_value(high),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(
        traced.execute_value(high + 8).unwrap().to_string(),
        "TypeError"
    );
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn native_async_stack_stress() {
    let root = std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE");
    let stress = std::path::PathBuf::from(root).join("JSTests/stress");
    for case in [
        "basic",
        "bound-functions-basic",
        "nested",
        "nested-deep",
        "promise-all-basic",
        "promise-allSettled-basic",
        "promise-any-basic",
        "promise-race-basic",
        "switch",
    ] {
        let name = format!("async-stack-trace-{case}.js");
        let source = std::fs::read_to_string(stress.join(&name)).unwrap();
        // -e uses the command-line URL in both engines. Keep the fixture's
        // own assertions and run each scenario once, including the deep
        // case which divides testLoopCount by ten.
        assert!(source.contains("testLoopCount") && source.contains(&name));
        let loops = if case == "nested-deep" { "10" } else { "1" };
        compare(
            &source
                .replace("testLoopCount", loops)
                .replace(&name, "[Command Line]"),
        );
    }
    for name in [
        "error-stack-trace-limit-nan.js",
        "error-stack-trace-limit-own-data-property.js",
    ] {
        compare(&std::fs::read_to_string(stress.join(name)).unwrap());
    }
}

#[test]
fn file_locations_belong_to_the_script() {
    let mut file = script(
        "function trouble(){let x=null;x.z}\ntry{trouble()}catch(e){e.sourceURL+' '+e.stack}",
    );
    file.set_source_url("scripts/fault.js");
    assert_eq!(
        file.execute_value(10_000).unwrap().to_string(),
        "scripts/fault.js trouble@scripts/fault.js:1:32\nglobal code@scripts/fault.js:2:12"
    );
}
