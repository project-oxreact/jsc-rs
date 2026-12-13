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
