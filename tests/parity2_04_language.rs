// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser::{parse, parse_module};
use std::{env, process::Command};

fn check(source: &str, expected: &str) {
    for shell in [
        Some(env!("CARGO_BIN_EXE_jsc").into()),
        env::var_os("NATIVE_JSC"),
    ]
    .into_iter()
    .flatten()
    {
        let output = Command::new(&shell).args(["-e", source]).output().unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{shell:?} {source}: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{expected}\n"),
            "{shell:?} {source}"
        );
    }
}

fn early_error(source: &str, token: &str, module: bool) {
    let syntax = if module {
        "checkModuleSyntax"
    } else {
        "checkScriptSyntax"
    };
    check(
        &format!(
            "try{{{syntax}({source:?}); print('accepted')}}catch(e){{print(String(e).split(':')[0])}}"
        ),
        "SyntaxError",
    );
    let input: Vec<_> = source.encode_utf16().collect();
    let err = if module {
        parse_module(&input).err()
    } else {
        parse(&input).err()
    }
    .expect(source);
    assert_eq!(
        err.span.start.offset,
        source[..source.rfind(token).unwrap()]
            .encode_utf16()
            .count(),
        "{source}: {err}"
    );
}

#[test]
fn contextual_labels() {
    check(
        r"var i=0; aw\u0061it: y\u0069eld: while (++i<4) {if (i==1) continue yield; break await} print(i)",
        "2",
    );
    check(
        r"'use strict'; await: {break aw\u0061it; print('bad')} print('ok')",
        "ok",
    );
    check(
        r"let: {break let} function f(){yield: {break yield} return 1} print(f())",
        "1",
    );
    for (src, token) in [
        ("'use strict'; yield: 1", "yield"),
        (r"function* g(){ y\u0069eld: 1 }", r"y\u0069eld"),
        ("async function f(){ await: 1 }", "await"),
        (r"class C { static { aw\u0061it: 1 } }", r"aw\u0061it"),
    ] {
        early_error(src, token, false);
    }
    early_error("await: 1", "await", true);
    early_error(r"function f(){aw\u0061it: 1}", r"aw\u0061it", true);
}

#[test]
fn catch_parameter_environment() {
    check(
        r"let x='outer', get, body; try {throw []}
        catch ([f = () => x]) { get=f; let x='inner'; body=()=>x }
        print(get(),body())",
        "outer inner",
    );
    check(
        r"var saved=[]; for(let i=0;i<3;i++) {
        try {throw {a:[i]}} catch ({a:[x,y=x+1], f=()=>x+y}) {saved.push(f); x++}
        } print(saved[0](),saved[1](),saved[2]())",
        "2 4 6",
    );
    check(
        r"let x=5; try { try {throw []} catch([a=x,x]) {print('body')} finally {print('finally')} }
        catch(e){print(e.name,x)}",
        "finally\nReferenceError 5",
    );
    check(
        r"try{throw {x:1,z:3}}catch({['x']:x,...rest}){print(x,rest.z)}
        try{throw 2}catch(e){var e=4;print(e)}print(e)",
        "1 3\n4\nundefined",
    );
    check(
        r"try{try{throw null}catch({}){print('body')}}catch(e){print(e.name)}",
        "TypeError",
    );
}

#[test]
fn catch_early_errors() {
    for (src, token) in [
        ("try{}catch([x,{y:x}]){}", "x"),
        ("try{}catch({x}){{var x}}", "x"),
        ("try{}catch([x]){let x}", "x"),
        ("try{}catch({x} = {}){}", "="),
        ("try{}catch([...a,b]){}", ","),
        ("'use strict';try{}catch({eval}){}", "eval"),
        ("function f(){try{}catch([a]){function a(){}}}", "a()"),
    ] {
        early_error(src, token, false);
    }
    early_error("try{}catch({await}){}", "await", true);
}

#[test]
fn symbol_heritage_defers_throw_to_super() {
    check(
        r"class S extends Symbol {}
        print(Object.getPrototypeOf(S)===Symbol,Object.getPrototypeOf(S.prototype)===Symbol.prototype);
        try {new S()} catch(e){print(e.name)}
        class T extends S {constructor(){print('before');super(print('arg'));print('after')}}
        try {new T()} catch(e){print(e.name)}",
        "true true\nTypeError\nbefore\narg\nTypeError",
    );
    check(
        r"class S extends Symbol {constructor(){return {x:1}}}
        print(new S().x);try{class X extends Symbol.for{}}catch(e){print(e.name)}",
        "1\nTypeError",
    );
    check(
        r"class S extends Symbol {constructor(){super({toString(){print('coerce')}})}}
        try{new S()}catch(e){print(e.name)}",
        "TypeError",
    );
}

#[test]
fn symbol_construct_diagnostics() {
    check(
        "let Base=Symbol;class S extends Base{};class T extends Symbol{constructor(){super()}};for(let c of [S,T])try{new c()}catch(e){print(e.name,e.message)}",
        "TypeError function is not a constructor (evaluating 'super(...args)')\nTypeError function is not a constructor (evaluating 'super()')",
    );
}

#[test]
fn label_errors_use_the_offending_utf16_token() {
    for (statement, token, message) in [
        (
            "break missing",
            "missing",
            "Cannot use the undeclared label 'missing'.",
        ),
        (
            r"continue aw\u0061it",
            r"aw\u0061it",
            "Cannot use the undeclared label 'await'.",
        ),
        (
            "target: {continue target",
            "target",
            "Cannot continue to the label 'target' as it is not targeting a loop.",
        ),
    ] {
        let close = if statement.contains('{') { "}" } else { "" };
        let source = format!(";\r\n'😀'; {statement}\r\n;{close}");
        let units: Vec<_> = source.encode_utf16().collect();
        let start = source[..source.rfind(token).unwrap()]
            .encode_utf16()
            .count();
        let end = start + token.encode_utf16().count();
        for (goal, err) in [
            ("checkScriptSyntax", parse(&units).err()),
            ("checkModuleSyntax", parse_module(&units).err()),
        ] {
            let span = err.expect(&source).span;
            assert_eq!(span.range(), start..end);
            assert_eq!((span.start.line, span.start.column), (2, start - 3));
            assert_eq!((span.end.line, span.end.column), (2, end - 3));
            check(
                &format!("try{{{goal}({source:?})}}catch(e){{print(e)}}"),
                &format!("SyntaxError: {message}:2"),
            );
        }
    }
}

#[test]
fn contextual_label_diagnostics() {
    check(
        r#"for (let [goal,src] of [
            [checkScriptSyntax, "function* g(){\nyield: 1}"],
            [checkModuleSyntax, "function* g(){\nyield: 1}"],
            [checkModuleSyntax, "function f(){\nawait: 1}"],
            [checkModuleSyntax, "async function f(){\nawait: 1}"],
            [checkModuleSyntax, "aw\\u0061it: 1"],
            [checkScriptSyntax, "x: x:\n;"],
            [checkScriptSyntax, "x: {x:\n;}"],
            [checkScriptSyntax, "x: {function f(){break x\n;}}"],
            [checkScriptSyntax, "x: {break\nx;}"],
            [checkScriptSyntax, "x: while(0){class C{static {continue x;}}}"]
        ]) try {goal(src);print("accepted")} catch(e) {print(e)}"#,
        r"SyntaxError: Cannot use 'yield' as a label in a generator function.:2
SyntaxError: Cannot use 'yield' as a label in strict mode.:2
SyntaxError: Cannot use 'await' as a label in a module.:2
SyntaxError: Cannot use 'await' as a label in an async function.:2
SyntaxError: Unexpected escaped characters in keyword token: 'aw\u0061it':1
SyntaxError: Unexpected token ';'. Attempted to redeclare the label 'x'.:2
SyntaxError: Unexpected token ';'. Cannot find scope for the label 'x'.:2
SyntaxError: Cannot use the undeclared label 'x'.:1
SyntaxError: 'break' is only valid inside a switch or loop statement.:2
SyntaxError: 'continue' cannot cross static block boundary.:1",
    );
}

#[test]
fn runtime_error_origins() {
    check(
        r#"class T extends Symbol {constructor(){
    super("a");
}}
try {new T()} catch(e) {print(e.name,e.line,e.column,e.message)}
try { try{throw []}catch([a=x,x]){print("bad")} }catch(e){print(e.name,e.line,e.column,e.message)}"#,
        r#"TypeError 2 10 function is not a constructor (evaluating 'super("a")')
ReferenceError 5 30 Cannot access 'x' before initialization."#,
    );
}

#[test]
fn implicit_super_has_its_own_source_origin() {
    check(
        r#"class S extends Symbol {}
class T extends S {}
class V extends Symbol {constructor(...a){super(...a)}}
for(let c of [S,T,V])try{new c()}catch(e){
    print(e.name,e.line,e.column,typeof e.sourceURL,e.stack.split("\n")[0])
}"#,
        "TypeError 1 28 undefined Symbol@[native code]\nTypeError 1 28 undefined Symbol@[native code]\nTypeError 3 48 string Symbol@[native code]",
    );
}

#[test]
fn catch_errors_keep_name_spans_and_report_the_validation_line() {
    for (source, name, diagnostic) in [
        (
            "try{}catch([x,\n...x\n]){}",
            "x",
            "Unexpected identifier 'x'. Cannot declare a lexical variable twice: 'x'.:3",
        ),
        (
            "try{}catch([x,\nx=1]){}",
            "x",
            "Unexpected identifier 'x'. Cannot declare a lexical variable twice: 'x'.:2",
        ),
        (
            "try{}catch({x,\nx\n}){}",
            "x",
            "Unexpected token '}'. Cannot declare a lexical variable twice: 'x'.:3",
        ),
        (
            "try{}catch([x]){let x\n}",
            "x",
            "Cannot declare a let variable twice: 'x'.:2",
        ),
        (
            "try{}catch({x}){{var x\n}}",
            "x",
            "Cannot declare a var variable that shadows a let/const/class variable: 'x'.:2",
        ),
        (
            "try{}catch({x}){function x()\n{\n}\n}",
            "x",
            "Cannot declare a function that shadows a let/const/class/function variable 'x'.:4",
        ),
        (
            "try{}catch({x} \n= {}){}",
            "=",
            "Unexpected token '='. Expected ')' to end a 'catch' target.:2",
        ),
        (
            "try{}catch([...a,\nb]){}",
            ",",
            "Unexpected token ','. Expected a closing ']' following a rest element destructuring pattern.:1",
        ),
        (
            "'use strict';try{}catch({eval\n}){}",
            "eval",
            "Cannot destructure to a variable named 'eval' in strict mode.:2",
        ),
        (
            "'use strict';try{}catch(arguments\n){}",
            "arguments",
            "Cannot declare a catch variable named 'arguments' in strict mode.:2",
        ),
    ] {
        let units: Vec<_> = source.encode_utf16().collect();
        let start = source.rfind(name).unwrap();
        for (goal, result) in [
            ("checkScriptSyntax", parse(&units).err()),
            ("checkModuleSyntax", parse_module(&units).err()),
        ] {
            assert_eq!(
                result.expect(source).span.range(),
                start..start + name.len()
            );
            check(
                &format!("try{{{goal}({source:?})}}catch(e){{print(e)}}"),
                &format!("SyntaxError: {diagnostic}"),
            );
        }
    }
    check(
        r#"try{checkModuleSyntax("try{}catch({await\n}){}")}catch(e){print(e)}"#,
        "SyntaxError: Cannot use 'await' as a catch parameter name in a module.:2",
    );
}

#[test]
fn abrupt_property_assignment_reaches_the_right_catch_binding() {
    check(
        r#"function run(simple,failKey) {
    let log=[], key={[Symbol.toPrimitive](hint){log.push(hint);if(failKey)throw ["key"];return "a"}};
    let obj={get a(){log.push("get");return 1},set a(v){log.push("set")}};
    function rhs(){log.push("rhs"); throw ["rhs"]}
    try { if(simple)obj[key]=rhs();else obj[key]+=rhs() }
    catch([reason]) {print(simple,failKey,log.join(","),reason)}
}
for (let a of [true,false]) for(let b of [true,false]) run(a,b)"#,
        "true true rhs rhs\ntrue false rhs rhs\nfalse true string key\nfalse false string,get,rhs rhs",
    );
}
