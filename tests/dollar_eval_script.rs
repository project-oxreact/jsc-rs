// SPDX-License-Identifier: BSD-3-Clause

//! The shell `$.evalScript` method: source conversion before the receiver's
//! `global` lookup, script-goal evaluation in the selected realm, completion
//! values, borrowed receivers and exception propagation.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('type',function(){var d=Object.getOwnPropertyDescriptor($,'evalScript');return [typeof $.evalScript,$.evalScript.length,$.evalScript.name,d.writable,d.enumerable,d.configurable].join('|')});
show('global-name',function(){return typeof evalScript});
show('direct',function(){return $.evalScript('1+1')});
show('missing',function(){return String($.evalScript())});
show('null-source',function(){return String($.evalScript(null))});
show('values',function(){return [$.evalScript('var a=1; a+2'),$.evalScript('var b=1;'),$.evalScript('3;4')].join('|')});
show('extra',function(){return $.evalScript('1+2',3,4)});
show('throw',function(){try{$.evalScript('throw new RangeError("x")')}catch(e){return e.name+'|'+e.message}return 'no'});
show('syntax',function(){try{$.evalScript('1+')}catch(e){return e.name+'|'+e.message}return 'no'});
show('symbol',function(){try{$.evalScript(Symbol('s'))}catch(e){return e.name+'|'+e.message}return 'no'});
show('order',function(){var log=[];var r={get global(){log.push('g');return globalThis}};var v=$.evalScript.call(r,{toString(){log.push('s');return '1+1'}});return [v,log.join(',')].join('|')});
show('getter-throw',function(){var r={get global(){throw new RangeError('g')}};try{$.evalScript.call(r,'1')}catch(e){return e.name+'|'+e.message}return 'no'});
show('bad-global',function(){try{$.evalScript.call({global:{}},'1')}catch(e){return e.name+'|'+e.message}return 'no'});
show('undefined-global',function(){try{$.evalScript.call({},'1')}catch(e){return e.name+'|'+e.message}return 'no'});
show('null-this',function(){try{$.evalScript.call(null,'1')}catch(e){return e.name+'|'+e.message}return 'no'});
show('undefined-this',function(){try{$.evalScript.call(undefined,'1')}catch(e){return e.name+'|'+e.message}return 'no'});
show('new',function(){try{return new $.evalScript('1')}catch(e){return e.name+'|'+e.message}});
show('scope',function(){var local=7;function f(){let inner=8;return [$.evalScript('typeof local'),$.evalScript('typeof inner')].join('|')}return f()});
show('main-bindings',function(){$.evalScript('var evalScriptGlobal=41;let mainLet=41;const mainConst=7;function mainFn(){return 9}');return [evalScriptGlobal,$.evalScript('mainLet+1'),$.evalScript('mainConst'),$.evalScript('mainFn()')].join('|')});
show('realm',function(){var r=$.createRealm();var g=r.global;var v=$.evalScript.call(r,'var realmVar=41; realmVar+1');return [v,g.realmVar,typeof globalThis.realmVar].join('|')});
show('realm-lexical',function(){var r=$.createRealm();var g=r.global;$.evalScript.call(r,'let realmLet=5');return $.evalScript.call(r,'realmLet')});
show('realm-this',function(){var r=$.createRealm();return $.evalScript.call(r,'this===globalThis')});
show('realm-eval-shadow',function(){var r=$.createRealm();r.global.eval=function(){return 'shadow'};return $.evalScript.call(r,'1+1')});
show('realm-array',function(){var r=$.createRealm();return $.evalScript.call(r,'new Array(1,2,3) instanceof globalThis.Array')});
show('realm-throw',function(){var r=$.createRealm();var g=r.global;try{$.evalScript.call(r,'throw new globalThis.TypeError("realm")')}catch(e){return [e.name,e.message,typeof g.TypeError,e instanceof g.TypeError].join('|')}return 'no'});
show('call',function(){var r=$.createRealm();return $.evalScript.call(r,'1+1')});
show('apply',function(){var r=$.createRealm();return $.evalScript.apply(r,['1+1'])});
show('bind',function(){var r=$.createRealm();return $.evalScript.bind(r)('1+1')});
show('reflect',function(){var r=$.createRealm();return Reflect.apply($.evalScript,r,['1+1'])});
show('redecl-var-let',function(){var r=$.createRealm();var f=$.evalScript.bind(r);f('var a=1');r.global.side=0;try{f('side=1;let a=2')}catch(e){return [e.name,e.message,r.global.side].join('|')}return 'no'});
show('redecl-let-var',function(){var r=$.createRealm();var f=$.evalScript.bind(r);f('let a=1');var v=f('var a=2');return [v,f('a'),r.global.a].join('|')});
show('redecl-let-var-noinit',function(){var r=$.createRealm();var f=$.evalScript.bind(r);f('let a=1');r.global.side=0;try{f('side=1;var a')}catch(e){return [e.name,e.message,r.global.side,f('a')].join('|')}return 'no'});
show('preserved',function(){return [typeof $.detachArrayBuffer,typeof releaseWeakRefs,typeof $.clearKeptObjects,typeof $.gc].join('|')});"#;

const EXPECTED: &[&str] = &[
    "type:function|1|evalScript|true|true|true",
    "global-name:undefined",
    "direct:2",
    "missing:undefined",
    "null-source:null",
    "values:3||4",
    "extra:3",
    "throw:RangeError|x",
    "syntax:SyntaxError|Unexpected end of script",
    "symbol:TypeError|Cannot convert a symbol to a string",
    "order:2|s,g",
    "getter-throw:RangeError|g",
    "bad-global:Error|Expected global to point to a global object",
    "undefined-global:Error|Expected global to point to a global object",
    "null-this:TypeError|null is not an object (evaluating '$.evalScript.call(null,'1')')",
    "undefined-this:TypeError|undefined is not an object (evaluating '$.evalScript.call(undefined,'1')')",
    "new:TypeError|function is not a constructor (evaluating 'new $.evalScript('1')')",
    "scope:undefined|undefined",
    "main-bindings:41|42|7|9",
    "realm:42|41|undefined",
    "realm-lexical:5",
    "realm-this:true",
    "realm-eval-shadow:2",
    "realm-array:true",
    "realm-throw:TypeError|realm|function|true",
    "call:2",
    "apply:2",
    "bind:2",
    "reflect:2",
    "redecl-var-let:SyntaxError|Can't create duplicate variable that shadows a global property: 'a'|0",
    "redecl-let-var:|1|2",
    "redecl-let-var-noinit:SyntaxError|Can't create duplicate variable: 'a'|0|1",
    "preserved:function|function|function|function",
];

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run dollar evalScript shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

#[test]
fn dollar_eval_script_matches_the_shell() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn dollar_eval_script_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_eval_script_receiver_error_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/eval-script-global-access-exception-check.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned {}: {error}", path.display()));
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
