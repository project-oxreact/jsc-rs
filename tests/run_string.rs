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
