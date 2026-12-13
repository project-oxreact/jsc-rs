// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::{Script, compile};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        r#"let f=runString, d=Object.getOwnPropertyDescriptor(globalThis,'runString');
    print(typeof f,f===d.value,f.name,f.length,d.enumerable,d.writable,d.configurable);
    let g=f.call(null,"var self=this; 5");
    print(g===g.self,g!==globalThis,g.runString!==f,g.runString instanceof g.Function);
    print(g.arguments.length,f().arguments.length);
    try{new runString()}catch(e){print(e.name)}"#,
        "function true runString 1 false true true\ntrue true true true\n0 0\nTypeError",
    ),
    (
        r#"const o={x:2}, s=Symbol();
    let g=runString("var a=arguments; a[0].x++; gc(); var obj={};",o,s,o,undefined);
    let d=Object.getOwnPropertyDescriptor(g,'arguments');
    print(g.a===g.arguments,d.writable,d.enumerable,d.configurable,g.a.length,3 in g.a);
    print(g.a[0]===o,g.a[1]===s,g.a[2]===o,o.x,g.obj instanceof g.Object,g.obj instanceof Object);
    print(g.a instanceof g.Array,g.a instanceof Array,$.globalObjectFor(g.a)===g)"#,
        "true true true true 4 true\ntrue true true 3 true false\ntrue false true",
    ),
    (
        r#"let x=99;var y=10;
    let g=runString("let x=2; var y=3; function bump(){return ++x + ++y}");
    gc(); print(g.x,g.y,g.bump(),g.eval('x'),x,y);
    let h=g.runString("var z=typeof x; var back=arguments[0];",g);
    print(h.z,h.back===g,h.Array!==g.Array,h.Array!==Array,g.bump())"#,
        "undefined 3 7 3 99 10\nundefined true true true 9",
    ),
    (
        r#"let o={}, f=runString;
    let g=f({[Symbol.toPrimitive](hint){print(hint);gc();return 'var got=arguments[0]'}},(print('arg'),o));
    print(g.got===o);
    try{f({toString(){throw o}})}catch(e){print(e===o)}
    try{f(Symbol())}catch(e){print(e.name)}
    try{f('throw arguments[0]',o)}catch(e){print(e===o)}
    try{f('throw new Error("foreign")')}catch(e){print(e.message,e instanceof Error)}
    try{f('let a=;')}catch(e){print(e.name,e.line,e instanceof SyntaxError)}"#,
        "arg\nstring\ntrue\ntrue\nTypeError\ntrue\nforeign false\nSyntaxError 1 false",
    ),
    (
        r#"let g=runString("print('inner'); Promise.resolve(3).then(x=>{print('inner job',x);globalThis.x=x})");
    print('outer',g.x);gc();Promise.resolve().then(()=>print('outer job',g.x))"#,
        "inner\nouter undefined\ninner job 3\nouter job 3",
    ),
    (
        r#"let g=runString("\nvar e=new Error();");
    print(g.e.line,g.e.sourceURL,g.e.stack.split('\n')[0],g.e.stack.split('\n')[1]);
    try{runString("\nlet x=;")}catch(e){print(e.line,e.sourceURL)}"#,
        "2 undefined global code@ runString@[native code]\n2 [Command Line]",
    ),
    (
        r#"let f=runString.bind(null,"var n=arguments[0];");
    print(f(42).n);
    let g=runString({toString(){runString=()=>0;return "var a=1"}});
    print(g.a,runString(),g.runString("var a=2").a)"#,
        "42\n1 0 2",
    ),
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(150_000, |args| {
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
fn fresh_globals() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_fresh_globals() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for &(source, expected) in CASES {
        let native = Command::new("timeout")
            .arg("15s")
            .arg(&shell)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(native.status.success(), "{source} {native:?}");
        assert_eq!(
            String::from_utf8(native.stdout).unwrap().trim_end(),
            expected,
            "{source}"
        );
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn shared_limits() {
    use jsc_rs::interpreter::Error;
    for src in [
        "runString('')",
        "runString('for(let i=0;i<100;i++){}')",
        "runString('Promise.resolve().then(()=>{for(let i=0;i<100;i++)globalThis.x=i})')",
        "runString(' '.repeat(4096))",
    ] {
        let script = script(src);
        assert!(
            matches!(
                script.execute_value(if src == "runString('')" { 100 } else { 1000 }),
                Err(Error::BudgetExceeded(_))
            ),
            "{src}"
        );
        script.execute_value(100_000).unwrap();
    }
    assert!(matches!(
        script("runString(' '.repeat(16385))").execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "eval source limit",
            ..
        })
    ));
    assert!(matches!(
        script("for(let i=0;i<32;i++)runString('')").execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "shell global limit",
            ..
        })
    ));
    assert_eq!(
        output(
            r#"function deep(n){if(n)return deep(n-1);return runString("function recurse(i){if(i)recurse(i-1)}recurse(160)")}
    try{deep(150)}catch(e){print(e.name,e instanceof RangeError)}
    print(runString('var ok=1').ok)"#
        ),
        "RangeError false\n1"
    );
}

#[test]
fn isolated_capabilities_and_origin() {
    use jsc_rs::compiler::{ScriptLoader, compile_with_loader};
    use std::rc::Rc;
    assert_eq!(
        output(
            "let g=runString('');print(typeof g.load,typeof g.read,typeof g.run,typeof g.fetch,typeof g.checkSyntax)"
        ),
        "undefined undefined undefined undefined undefined"
    );
    struct Map;
    impl ScriptLoader for Map {
        fn load(
            &self,
            caller: &str,
            request: &str,
            relative: bool,
            _limit: usize,
        ) -> Option<(String, String)> {
            assert!(relative);
            match (caller, request) {
                ("entry", "start") => Some((
                    "parent".into(),
                    r#"runString("function read(){return load('leaf','caller relative')}")"#.into(),
                )),
                ("parent", "leaf") => Some(("leaf".into(), "this".into())),
                _ => panic!("unexpected load {caller} {request}"),
            }
        }
    }
    let mut test = compile_with_loader(
        &"let g=load('start','caller relative');gc();g.read()===g"
            .encode_utf16()
            .collect::<Vec<_>>(),
        Rc::new(Map),
    )
    .unwrap();
    test.set_source_url("entry");
    assert_eq!(test.execute_value(50_000).unwrap().to_string(), "true");
}

#[test]
fn worker_restrictions_survive_realm_creation() {
    use jsc_rs::interpreter::Error;
    let worker = script(r#"$.agent.start("runString('print(1)')")"#);
    assert!(matches!(
        worker.execute_value(100_000),
        Err(Error::Unsupported {
            opcode: "agent worker output",
            ..
        })
    ));
}
