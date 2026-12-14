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
