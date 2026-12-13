// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::modules::{self, Error};
use jsc_rs::parser::{self, ExportSource, ImportName, Module, StmtKind};
use std::collections::HashMap;

fn parse(source: &str) -> Module {
    parser::parse_module(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e}"))
}

#[test]
fn static_requests_and_bindings() {
    let m = parse("import 'side'; import d,* as all from './a'; import {default as e, x, 'x-y' as y,} from './b';
                 export {x as value,y as 'x-y',d,all}; export {default as other} from 'lib';
                 export * from './c'; export * as ns from './a'; export {} from 'side';");
    assert_eq!(
        m.requests,
        ["side", "./a", "./b", "lib", "./c", "./a", "side"]
    );
    assert_eq!(m.imports.len(), 5);
    assert_eq!(m.imports[0].imported, ImportName::Name("default".into()));
    assert_eq!(m.imports[1].imported, ImportName::Namespace);
    assert_eq!(m.imports[4].request, 2);
    assert_eq!(m.exports[0].source, ExportSource::Local("x".into()));
    assert_eq!(
        m.exports[5].source,
        ExportSource::ReExport {
            request: 5,
            imported: ImportName::Namespace
        }
    );
    assert_eq!(m.star_exports, [4]);
    assert!(m.program.body.is_empty());
}

#[test]
fn declarations_remain_executable() {
    let m = parse("export {later}; export const {a:b,c}=obj, [x,y]=pair; export var i,j;
                 export function f(){} export class C{} let later; export default async function g(){return await f()}");
    let names: Vec<_> = m.exports.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["later", "b", "c", "x", "y", "i", "j", "f", "C", "default"]
    );
    assert_eq!(
        m.exports.last().unwrap().source,
        ExportSource::Local("g".into())
    );
    assert!(m.program.strict && m.program.functions.iter().all(|f| f.strict));
    assert_eq!(m.program.body.len(), 6);
    for (source, kind) in [
        ("export default class {}", 0),
        ("export default function(){}", 1),
        ("export default 2+3", 2),
    ] {
        let m = parse(source);
        assert!(matches!(
            (&m.program.stmt(m.program.body[0]).kind, kind),
            (StmtKind::Class(_), 0) | (StmtKind::Function(_), 1) | (StmtKind::Declaration(_), 2)
        ));
        assert!(parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_err());
    }
}

#[test]
fn module_early_errors() {
    for source in [
        "import {x} from 'a'; let x",
        "import {x} from 'a'; import x from 'b'",
        "function f(){} var f",
        "function f(){} function f(){}",
        "export {x}",
        "export {x as a,x as a} from 'a'",
        "export default 1; export default 2",
        "export * as a from 'x'; export const a=2",
        "export {default}",
        "export {'name'}",
        "export default function f(){} let f",
        "export default 3,4",
        "import {default} from 'a'",
        "import {a as eval} from 'a'",
        "import * as arguments from 'a'",
        "import {x} from a",
        "import x, from 'b'",
        "import * from 'a'",
        "import()",
        "import.other",
        "export * from 'x' with {type:'json', 'type':'text'}",
        "import a from 'x' with {type:json}",
        "export * from 'x' with {other:'json'}",
        "if(1) import 'x'",
        "{ export let x }",
        "function f(){export {f}}",
        "await",
        "function f(a=await 1){}",
        "async function f(a=await 1){}",
        "function f(){await 1}",
        "(a=await 1)=>a",
        "()=>await 1",
        "class A { x=await 1 }",
        "class A { static { await 1 } }",
        "import {x as await} from 'dep'",
        "let await",
        "function f(await){}",
        "function f(){var await}",
        "var eval",
        "function f(a,a){}",
        "delete x",
        "return 4",
        "010",
        "<!-- comment\n1",
    ] {
        assert!(
            parser::parse_module(&source.encode_utf16().collect::<Vec<_>>()).is_err(),
            "{source}"
        );
    }
    assert!(parser::parse(&"function f(await){};010".encode_utf16().collect::<Vec<_>>()).is_ok());
}

#[test]
fn graph_identity_and_order() {
    let files = HashMap::from([
        (
            "app/main",
            "import './a';import '../lib';import './dir/../a'; export * from './a';",
        ),
        (
            "app/a",
            "import './main';import '../lib';export {v as x} from 'lib';export * from 'lib'",
        ),
        ("lib", "export const v=1; export default 3"),
        ("unreachable", "this is invalid"),
    ]);
    let graph = modules::link("./app/main", &files).unwrap();
    assert_eq!(
        graph.evaluation_order().collect::<Vec<_>>(),
        ["lib", "app/a", "app/main"]
    );
    assert_eq!(graph.export_names().collect::<Vec<_>>(), ["v", "x"]);
}

#[test]
fn ambiguity_and_reexport_cycles() {
    let mut files = HashMap::from([
        ("a", "export let x=1,y=2;export default 3"),
        ("b", "import {x} from 'a'; export {x};export const y=0"),
        (
            "both",
            "export * from 'a'; export * from 'b';export * from 'cycle'",
        ),
        ("cycle", "export * from 'both'; export {x as a} from 'both'"),
        ("main", "import {y} from 'both'"),
    ]);
    let names = |id: &str| {
        modules::link(id, &files)
            .unwrap()
            .export_names()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(names("both"), ["a", "x"]);
    assert!(matches!(
        modules::link("main", &files),
        Err(Error::AmbiguousExport { .. })
    ));
    files.insert(
        "both",
        "export * from 'a';export * from 'b';export {y} from 'a'",
    );
    modules::link("main", &files).unwrap();
    files.insert("both", "export {a as y} from 'cycle'");
    files.insert("cycle", "export {y as a} from 'both'");
    assert!(matches!(
        modules::link("main", &files),
        Err(Error::MissingExport { .. })
    ));
    files.insert("main", "import '../escape'");
    assert!(matches!(
        modules::link("main", &files),
        Err(Error::InvalidSpecifier(_))
    ));
    files.insert("main", "import './missing'");
    assert!(matches!(
        modules::link("main", &files),
        Err(Error::MissingModule { .. })
    ));
}

fn output(files: &[(&str, &str)]) -> String {
    let files: HashMap<_, _> = files.iter().copied().collect();
    let program = modules::link("main", &files).unwrap().compile().unwrap();
    let mut lines = Vec::new();
    program
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap();
    lines.join("\n")
}

#[test]
fn live_bindings_across_reexports() {
    assert_eq!(output(&[
        ("main","import first,{count as n, inc, read} from './api'; import './counter'; let count=9;
          print(first,n,read(),count); inc(); print(first,n,read(),count);
          try{n=3}catch(e){print(e.name,n)}"),
        ("api","export * from './counter';export {default} from './counter';"),
        ("counter","print('counter');export let count=1; export default count; export function inc(){count++}export const read=()=>count;")
    ]),"counter\n1 1 1 9\n1 2 2 9\nTypeError 2");
}

#[test]
fn cyclic_linking_hoists_functions_but_checks_lexical_tdz() {
    assert_eq!(
        output(&[
            (
                "main",
                "import {b} from 'b'; export function f(){return 3} export var v=7;export let a=9;print(b(),v);"
            ),
            (
                "b",
                "import {f,v,a} from 'main'; print(f(),v);try{print(a)}catch(e){print(e.name)} export function b(){return a}"
            )
        ]),
        "3 undefined\nReferenceError\n9 7"
    );
}

#[test]
fn module_and_eval_share_the_global_registry() {
    assert_eq!(
        output(&[(
            "main",
            "const log=print; const n=5; (0,eval)('var n=8; var parseInt=()=>7');
         log(globalThis.print===log,eval('n'),Function('return n')(),parseInt('2'));
         try{eval('with({}){}')}catch(e){log(e.name)}"
        )]),
        "true 5 8 7\nSyntaxError"
    );
}

#[test]
fn strict_and_isolated() {
    assert_eq!(output(&[
        ("main","import C from 'c'; import f from 'f';var secret=4;print(this,globalThis.secret, f(), f.name, C.name, new C().get());
          try{missing=1}catch(e){print(e.name)}"),
        ("c","export default class {get(){return 2}}"),
        ("f","let secret=5;export default function(){return [this===undefined,eval('secret'),Function('return typeof secret')()].join()}")
    ]),"undefined undefined true,5,undefined default default 2\nReferenceError");
}

#[test]
fn exported_generators_read_live_bindings_after_resumption() {
    let main = "import start, {values, advance} from './stream';
                let a=start(), b=values();
                print(a.next().value, b.next().value);
                advance();
                print(a.next().value, b.next().value);";
    let stream = "let n=3;
                  export function advance(){ ++n }
                  export function* values(){ yield n; return n }
                  export default function* () { yield n*2; return n*2 }";
    assert_eq!(output(&[("main", main), ("stream", stream)]), "6 3\n8 4");
}

const NAMESPACE: &[(&str, &str)] = &[
    ("main", "import * as ns from './lib.js'; import {wrapped} from './api.js';
       print(ns===wrapped, Object.getPrototypeOf(ns)===null, Object.isExtensible(ns), ns[Symbol.toStringTag]);
       print(Object.keys(ns).join(), Object.isSealed(ns), Object.isFrozen(ns));
       let d=Object.getOwnPropertyDescriptor(ns,'x');
       ns.inc(); print(d.value,ns.x,ns.alias,d.writable,d.configurable,d.enumerable);
       print(Reflect.set(ns,'x',4), Reflect.deleteProperty(ns,'x'), Reflect.defineProperty(ns,'x',{value:2}), Reflect.defineProperty(ns,'x',{value:5}));
       print(Reflect.defineProperty(ns,'s',{value:'abc'}),Reflect.defineProperty(ns,'x',{writable:false}));
       try{ns.x=9}catch(e){print(e.name, ns.x)}
       try{Object.freeze(ns)}catch(e){print(e.name)}
       export {ns}"),
    ("lib.js","export const s='abc'; export let x=1; export {x as alias,x as '2',x as '10'}; export function inc(){eval('x++')}"),
    ("api.js","export * as wrapped from './lib.js'")
];

#[test]
fn namespace_is_live_and_read_only() {
    assert_eq!(
        output(NAMESPACE),
        "true true false Module\n10,2,alias,inc,s,x true false\n1 2 2 true false true\nfalse false true false\ntrue false\nTypeError 2\nTypeError"
    );
}

const CYCLE: &[(&str, &str)] = &[
    (
        "main",
        "import './dep.js'; export let n=1;export function get(){return this.n}",
    ),
    (
        "dep.js",
        "import * as ns from './main'; print('n' in ns); try{print(ns.n)}catch(e){print(e.name)}
       try{Object.getOwnPropertyDescriptor(ns,'n')}catch(e){print(e.name)}
       try{ns.get()}catch(e){print(e.name)}",
    ),
];

#[test]
fn namespace_checks_tdz_in_cycles() {
    assert_eq!(
        output(CYCLE),
        "true\nReferenceError\nReferenceError\nReferenceError"
    );
}

#[test]
fn host_can_read_entry_exports() {
    use jsc_rs::interpreter::RuntimeValue;
    let files = HashMap::from([
        (
            "main",
            "export {v as result} from 'dep';import {add} from 'dep';add();",
        ),
        ("dep", "export let v=40;export function add(){v+=2}"),
    ]);
    let script = modules::link("main", &files).unwrap().compile().unwrap();
    for _ in 0..2 {
        let RuntimeValue::Object(ns) = script.execute_value(10000).unwrap() else {
            panic!("expected a namespace")
        };
        assert_eq!(
            ns.get(&"result".encode_utf16().collect::<Vec<_>>())
                .unwrap()
                .to_string(),
            "42"
        );
    }
}

#[path = "modules/fixture.rs"]
mod fixture;

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_module_graphs() {
    for (i, files) in [NAMESPACE, CYCLE, JOBS, DIAMOND, WRITES]
        .into_iter()
        .enumerate()
    {
        let result = fixture::native(i, files);
        assert!(result.status.success(), "fixture {i}: {result:?}");
        assert_eq!(
            output(files),
            String::from_utf8(result.stdout).unwrap().trim_end(),
            "fixture {i}"
        );
    }
}

const JOBS: &[(&str, &str)] = &[
    (
        "main",
        "import {n, run} from './jobs.js'; import * as jobs from './jobs.js';
        run().then(value=>print('done',value,n,jobs.n)); print('main',n);",
    ),
    (
        "jobs.js",
        "export let n=1; export async function run(){n+=await 2;gc();return n}
        print('jobs',n);",
    ),
];

const DIAMOND: &[(&str, &str)] = &[
    (
        "main",
        "import * as ns from './barrel.js';
        import d,{value,inc} from './state.js'; import twice from './utils.js';
        print(Object.keys(ns).join(), d,value,ns.value,twice.name);
        inc(); print(d,value,ns.value,twice(ns.value),ns.read(),typeof arguments);",
    ),
    (
        "barrel.js",
        "export * from './a.js'; export * from './b.js'",
    ),
    (
        "a.js",
        "export * from './state.js'; export const conflict=1",
    ),
    (
        "b.js",
        "export {value,inc,read} from './state.js'; export const conflict=2",
    ),
    (
        "state.js",
        "print('once'); export let {value}={value:2}; export default value;
        export const inc=()=>value++; export function read(){return this.value}",
    ),
    ("utils.js", "export default x=>x*2"),
];

#[test]
fn async_exports_share_the_job_queue_and_roots() {
    assert_eq!(output(JOBS), "jobs 1\nmain 1\ndone 3 3 3");
}

#[test]
fn diamond_executes_once_and_excludes_conflicts() {
    assert_eq!(
        output(DIAMOND),
        "once\ninc,read,value 2 2 2 default\n2 3 3 6 3 undefined"
    );
}

#[test]
fn thrown_dependency_aborts_evaluation_and_shares_budget() {
    use jsc_rs::interpreter::Error as VmError;
    let mut files = HashMap::from([
        ("main", "import './first'; import './second';print('main')"),
        ("first", "print('start');throw 'failure'"),
        ("second", "print('second')"),
    ]);
    let mut lines = Vec::new();
    let result = modules::link("main", &files)
        .unwrap()
        .compile()
        .unwrap()
        .execute_value_with_output(10000, |args| lines.push(args[0].to_string()));
    assert_eq!(lines, ["start"]);
    assert!(matches!(result,Err(VmError::Thrown{value,..}) if value.to_string()=="failure"));
    files.insert("first", "for(let i=0;i<32;i++){}");
    let script = modules::link("main", &files).unwrap().compile().unwrap();
    assert!(matches!(
        script.execute_value(120),
        Err(VmError::BudgetExceeded(_))
    ));
    script.execute_value(10000).unwrap();
}

const WRITES: &[(&str, &str)] = &[
    (
        "main",
        "import {value} from './dep.js'; export let later=0;
        function read(){return value}
        try {value=print('rhs')} catch(e) {print(e.name,read())}
        try {eval('value++')} catch(e) {print(e.name,value)}
        print(eval('this')===undefined, (0,eval)('typeof later'));",
    ),
    (
        "dep.js",
        "import {later} from './main'; export let value=4;
        try{later=print('early')}catch(e){print(e.name)}
        try{later+=print('compound')}catch(e){print(e.name)}",
    ),
];

#[test]
fn graph_errors_retain_module_context() {
    let sources = HashMap::from([("main", "import './bad'"), ("bad", "export {missing}")]);
    let error = modules::link("main", &sources).unwrap_err();
    assert!(matches!(error, Error::Parse { module, .. } if module == "bad"));
    assert!(matches!(
        modules::link(&"a".repeat(4097), &sources),
        Err(Error::Limit)
    ));
}

#[test]
fn imported_assignments_check_initialization_before_the_rhs() {
    assert_eq!(
        output(WRITES),
        "ReferenceError\nReferenceError\nrhs\nTypeError 4\nTypeError 4\ntrue undefined"
    );
}

#[test]
fn await_is_scoped_to_the_module_body() {
    for source in [
        "await 1",
        "export default await 1",
        "if (false) { await 1 }",
        "export class C { [await key()](){} }",
        "export const {x=await 1}={}",
    ] {
        assert!(parse(source).top_level_await, "{source}");
        assert!(parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_err());
    }
    assert!(!parse("export async function f(){await 1} const g=async()=>await 2").top_level_await);
    assert!(parser::parse(&"var await=2;await++".encode_utf16().collect::<Vec<_>>()).is_ok());
    let sources = HashMap::from([("main", "export * from 'dep'"), ("dep", "if(false)await 1")]);
    let graph = modules::link("main", &sources).unwrap();
    assert!(graph.is_async());
    assert!(matches!(graph.compile(),Err(Error::AsyncRequired {module}) if module=="dep"));
}

#[test]
fn request_phase_type_and_spans_survive_syntax_analysis() {
    let text =
        "import defer * as ns from 'dep';\r\nexport {default} from 'mod' with {'type':'json',};";
    let m = parse(text);
    assert_eq!(m.requests, ["dep", "mod"]);
    let info = &m.request_info;
    assert!(info[0].deferred);
    assert!(!info[1].deferred);
    assert_eq!(&text[info[1].span.range()], "'mod'");
    assert_eq!(info[1].span.start.line, 2);
    assert_eq!(info[1].attributes[0].value, "json");
    assert_eq!(&text[info[1].attributes[0].span.range()], "'type':'json'");
    for s in [
        "import 'dep' with {type:'webassembly'}",
        "import 'dep' with {type:'css'}",
    ] {
        let files = HashMap::from([("main", s), ("dep", "throw 'must not execute'")]);
        assert!(
            matches!(modules::link("main",&files),Err(Error::UnsupportedRequest{specifier,..}) if specifier=="dep")
        );
    }
    assert_eq!(
        output(&[
            ("main", "import {x} from 'dep' with {};print(x)"),
            ("dep", "export let x=42")
        ]),
        "42"
    );
}

#[test]
fn module_errors_keep_the_offending_utf16_range() {
    for (source, name) in [
        ("let a;\r\nconst a=42", "a"),
        ("export {x as z, y as z};let x,y", "z"),
        ("import '😀';\u{2028}export {missing}", "missing"),
        ("import a from 'mod'; import {b as a} from 'dep'", "a"),
    ] {
        let units = source.encode_utf16().collect::<Vec<_>>();
        let error = parser::parse_module(&units).unwrap_err();
        assert_eq!(
            String::from_utf16(&units[error.span.range()]).unwrap(),
            name
        );
        assert_eq!(
            error.span.start.offset,
            source[..source.rfind(name).unwrap()].encode_utf16().count()
        );
    }
}

#[test]
fn module_code_uses_defining_source_ranges() {
    let main = "import {probe,meta} from './lib/code.js'; gc(); print(probe.toString());print(meta().url);let e=probe();print(e.line,e.sourceURL);print(e.stack.split('\\n')[0]);";
    let dep = "\n\nexport function probe(){return new Error('x')}\nexport function meta(){return import.meta}";
    assert_eq!(
        output(&[("main", main), ("lib/code.js", dep)]),
        "function probe(){return new Error('x')}\nlib/code.js\n3 lib/code.js\nprobe@lib/code.js:3:41"
    );
    let main = "import('./lib/code.js').then(m=>{gc();print(m.probe.toString());let e=m.probe();print(e.line,e.sourceURL)})";
    assert_eq!(
        output(&[("main", main), ("lib/code.js", dep)]),
        "function probe(){return new Error('x')}\n3 lib/code.js"
    );
}

fn pinned_resource(name: &str) -> String {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress/resources");
    let text = std::fs::read_to_string(root.join(name)).unwrap();
    assert!(text.len() < 2048);
    text
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn pinned_module_resources() {
    let barrel = pinned_resource("module-namespace-access-transitive-exports.js");
    let state = pinned_resource("module-namespace-access-transitive-exports-2.js");
    let value = pinned_resource("value-of-module.js");
    let string = pinned_resource("to-string-module.js");
    let files = [
        (
            "main",
            r#"import * as ns from './lib/barrel.js';
        import {test as live} from './lib/module-namespace-access-transitive-exports-2.js';
        import {valueOf as read} from './lib/value.js';
        import {toString as text} from './lib/string.js';
        print(live,ns.test,ns.cocoa(),read(),text());
        ns.change(); gc(); print(live,ns.cocoa(),ns.change.toString());"#,
        ),
        ("lib/barrel.js", barrel.as_str()),
        (
            "lib/module-namespace-access-transitive-exports-2.js",
            state.as_str(),
        ),
        ("lib/value.js", value.as_str()),
        ("lib/string.js", string.as_str()),
    ];
    let result = fixture::native(47, &files);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        output(&files),
        String::from_utf8(result.stdout).unwrap().trim_end()
    );
}

#[test]
fn module_origins_for_top_level_and_nested_evaluations() {
    let files = [
        (
            "main",
            "import 'lib';let e=new Error();print(e.sourceURL,e.line,e.stack.split('@')[0]);",
        ),
        (
            "lib",
            "\n\nlet e=new Error();print(e.sourceURL,e.line,e.stack.split('@')[0]);function nested(){return eval('new Error()')}let inner=nested();print(inner.sourceURL,inner.line,inner.stack.includes('nested@lib:3:'))",
        ),
    ];
    assert_eq!(
        output(&files),
        "lib 3 module code\nundefined 1 true\nmain 1 module code"
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn pinned_reexports_and_missing_self_import() {
    const A: &str = "module-loader-security-deep-a.js";
    const B: &str = "module-loader-security-deep-b.js";
    const C: &str = "module-loader-security-deep-c.js";
    const BAD: &str = "error-module.js";
    let records = [A, B, C, BAD].map(|id| (id, pinned_resource(id)));
    let files = records
        .each_ref()
        .map(|(name, text)| (*name, text.as_str()));
    let sources = HashMap::from(files);
    let reversed = files.into_iter().rev().collect::<HashMap<_, _>>();
    let graph = modules::link(A, &sources).unwrap();
    assert_eq!(graph.evaluation_order().collect::<Vec<_>>(), [C, B, A]);
    let script = graph.compile().unwrap();
    let jsc_rs::interpreter::RuntimeValue::Object(ns) = script.execute_value(20_000).unwrap()
    else {
        panic!("missing namespace")
    };
    for key in ["a", "b", "c"] {
        assert_eq!(
            ns.get(&key.encode_utf16().collect::<Vec<_>>())
                .unwrap()
                .to_string(),
            key
        );
    }
    let cold = modules::link(A, &reversed).unwrap().compile().unwrap();
    assert_eq!(cold.layout(), script.layout());

    // The self import is syntactically valid. Only linking can discover
    // that no declaration supplies the requested export.
    assert_eq!(parse(sources[BAD]).requests, ["./error-module.js"]);
    assert!(
        matches!(modules::link(BAD,&sources),Err(Error::MissingExport{module,name}) if module==BAD && name=="x")
    );
    let mut probe = files.to_vec();
    probe.push((
        "main",
        r#"import {a,b,c} from './module-loader-security-deep-a.js';
        print(a,b,c); import('./error-module.js').then(()=>print("unexpected"),e=>print(e.name));"#,
    ));
    let result = fixture::native(48, &probe);
    assert!(result.status.success(), "{result:?}");
    let expected = String::from_utf8(result.stdout).unwrap();
    assert_eq!(expected.trim_end(), "a b c\nSyntaxError");
    assert_eq!(output(&probe), expected.trim_end());
}
