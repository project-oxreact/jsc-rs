// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{ScriptLoader, compile, compile_with_loader},
    interpreter::Error,
};
use std::{process::Command, rc::Rc};

const SOURCE: &str = r#"
let f=checkModuleSyntax,d=Object.getOwnPropertyDescriptor(this,'checkModuleSyntax');
print(typeof f,f.name,f.length,d.value===f,d.writable,d.enumerable,d.configurable);
let g=createGlobalObject();
print(g.checkModuleSyntax!==f,g.checkModuleSyntax instanceof g.Function,typeof g.checkModuleSyntax('await 1'));
try{new checkModuleSyntax()}catch(e){print(e.name)}
print(typeof f(),typeof f.call(null,{[Symbol.toPrimitive](h){print(h);gc();return 'export default import.meta'}}));
let marker={};
try{f({toString(){throw marker}})}catch(e){print(e===marker)}
try{f(Symbol())}catch(e){print(e.name)}
let untouched=3;
let t=f('import {absent} from "missing";export * from "missing";globalThis.untouched=5;throw 7;await 0;');
print(typeof t,t>=0,untouched,typeof absent);
for(let s of ['return 2','\nwith({}){}','export default 2;\r\nexport default 3','export {nope};\n','let a;\nlet a','import x from "a";\u2028const x=1','var x;\nimport x from "m"', 'export let x;export {x}', 'const x;', 'export const x=;', 'export const x=','new.target']) {
    try{f(s);print('invalid success')}catch(e){print(typeof e,e)}
}
"#;

const EXPECTED: &str = "function checkModuleSyntax 1 true true false true
true true number
TypeError
string
number number
true
TypeError
number true 3 undefined
string SyntaxError: Return statements are only valid inside functions.:1
string SyntaxError: 'with' statements are not valid in strict mode.:2
string SyntaxError: Only one 'default' export is allowed.:2
string SyntaxError: Exported binding 'nope' needs to refer to a top-level declared variable.:2
string SyntaxError: Cannot declare a let variable twice: 'a'.:2
string SyntaxError: Cannot declare a const variable twice: 'x'.:2
string SyntaxError: Cannot declare an imported binding name twice: 'x'.:2
string SyntaxError: Cannot export a duplicate name 'x'.:1
string SyntaxError: Unexpected token ';'. const declared variable 'x' must have an initializer.:1
string SyntaxError: Unexpected token ';':1
string SyntaxError: Unexpected end of script:1
string SyntaxError: new.target is only valid inside functions or static blocks.:1";

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn output(s: &str) -> String {
    let mut lines = vec![];
    compile(&units(s))
        .unwrap()
        .execute_value_with_output(2_000_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| {
            if let Error::Thrown {
                value: jsc_rs::interpreter::RuntimeValue::Object(o),
                ..
            } = &e
            {
                panic!(
                    "exception: {:?}",
                    o.get(&units("message")).map(|v| v.to_string())
                );
            }
            panic!("{e:?} {lines:?}")
        });
    lines.join("\n")
}

#[test]
fn syntax_and_errors() {
    assert_eq!(output(SOURCE), EXPECTED);
}

#[test]
fn no_execution_or_loading() {
    struct Never;
    impl ScriptLoader for Never {
        fn load(&self, _: &str, _: &str, _: bool, _: usize) -> Option<(String, String)> {
            panic!("syntax check accessed loader")
        }
    }
    let source = "checkScriptSyntax('load(1); throw 2; import(3); runString(4)'); checkModuleSyntax('import \"missing\"; load(\"file\"); import(\"x\"); throw 0; Promise.resolve().then(()=>print(1))')";
    let script = compile_with_loader(&units(source), Rc::new(Never)).unwrap();
    script
        .execute_value_with_output(10_000, |_| panic!("syntax check ran code"))
        .unwrap();
    assert!(matches!(
        compile(&units("checkModuleSyntax(' '.repeat(4096))"))
            .unwrap()
            .execute_value(1000),
        Err(Error::BudgetExceeded(_))
    ));
    for s in [
        "checkScriptSyntax(' '.repeat(16385))",
        "checkModuleSyntax(' '.repeat(16385))",
        "checkModuleSyntax('('.repeat(80)+'x'+')'.repeat(80))",
    ] {
        assert!(matches!(
            compile(&units(s)).unwrap().execute_value(100_000),
            Err(Error::Unsupported { .. })
        ));
    }
}

fn native(s: &str) -> String {
    let shell = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    let out = Command::new("timeout")
        .arg("15s")
        .arg(shell)
        .args(["-e", s])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim_end().into()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_syntax_and_errors() {
    assert_eq!(native(SOURCE), EXPECTED);
    assert_eq!(output(SOURCE), EXPECTED);
}

fn pinned(name: &str) {
    let root = std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE");
    let path = std::path::PathBuf::from(root)
        .join("JSTests/stress")
        .join(name);
    let s = std::fs::read_to_string(path).unwrap();
    assert!(s.len() < 24 * 1024);
    assert_eq!(output(&s), native(&s), "{name}");
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn pinned_module_forms() {
    for name in [
        "modules-syntax.js",
        "modules-syntax-import-assertion.js",
        "modules-syntax-import-assertion-error.js",
        "modules-syntax-import-defer.js",
        "modules-syntax-import-defer-error.js",
        "modules-syntax-error-import-and-export-declarations-after-var.js",
    ] {
        eprintln!("{name}");
        pinned(name);
    }
}

#[test]
fn attribute_analysis_and_duplicate_keys() {
    let source = r#"for(let s of ['import "x" with {type:"text"}','export * as ns from "x" with {type:"css"}','import "x" with {type:"webassembly"}','import "x" with {type:"js"}','import "x" with {a:"b"}','import "x" with {type:3}','import "x" with {type:"json",type:"text"}']){try{print(typeof checkModuleSyntax(s))}catch(e){print(e)}}"#;
    assert_eq!(
        output(source),
        "number\nnumber\nnumber\nSyntaxError: :-1\nSyntaxError: :-1\nSyntaxError: Unexpected number '3'. Expected an attribute value.:1\nSyntaxError: Unexpected identifier 'type'. A duplicate key for import attributes 'type'.:1"
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn pinned_module_diagnostics() {
    for name in [
        "modules-syntax-error.js",
        "modules-syntax-error-with-names.js",
        "escaped-await-as-imported-binding-name.js",
        "async-await-module-reserved-word.js",
    ] {
        eprintln!("{name}");
        pinned(name);
    }
}

const GOALS: &str = r#"
const script=checkScriptSyntax, module=checkModuleSyntax;
print(script.name,script.length,script===globalThis.checkScriptSyntax);
let g=runString('');
print(g.checkScriptSyntax!==script,g.checkScriptSyntax instanceof g.Function);
let x=0;
print(typeof script({toString(){return 'x=1;throw 1'}}),x);
for(let src of ['import.meta','import "missing"','export default 1','await 1','let await;','function f(){var await=1}','class C{static{await 1}}','import.defer("x")','import("x", {with:{type:"json"}},)','import("x",{},1)','import.other','import.meta = 0','let x=']){
    for(let check of [script,module]){
        try{print(typeof check(src))}catch(e){print(e)}
    }
}
"#;

#[test]
fn separate_text_goals() {
    assert_eq!(
        output(GOALS),
        r#"checkScriptSyntax 1 true
true true
number 0
SyntaxError: import.meta is only valid inside modules.:1
number
SyntaxError: Unexpected string literal "missing". import call expects one or two arguments.:1
number
SyntaxError: Unexpected keyword 'export':1
number
SyntaxError: Unexpected number '1':1
number
number
SyntaxError: Cannot use 'await' as a lexical variable name in a module.:1
number
SyntaxError: Cannot use 'await' as a variable name in a module.:1
SyntaxError: Unexpected identifier 'await'. Cannot use 'await' within static block.:1
SyntaxError: Unexpected identifier 'await'. Cannot use 'await' within static block.:1
number
number
number
number
SyntaxError: Unexpected number '1'. import call expects one or two arguments.:1
SyntaxError: Unexpected number '1'. import call expects one or two arguments.:1
SyntaxError: Unexpected identifier 'other'. "import." can only be followed with meta or defer.:1
SyntaxError: Unexpected identifier 'other'. "import." can only be followed with meta or defer.:1
SyntaxError: import.meta is only valid inside modules.:1
SyntaxError: import.meta can't be the left hand side of an assignment expression.:1
SyntaxError: Unexpected end of script:1
SyntaxError: Unexpected end of script:1"#
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_text_goals() {
    assert_eq!(output(GOALS), native(GOALS));
}
