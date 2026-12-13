// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler, embedding,
    interpreter::{Error, RuntimeValue},
    modules,
};
use std::collections::HashMap;

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn run(script: &compiler::Script, budget: usize) -> Result<(RuntimeValue, String), Error> {
    let mut lines = Vec::new();
    let value = script.execute_value_with_output(budget, |args| {
        lines.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    })?;
    Ok((value, lines.join("\n")))
}

fn compile(source: &str, files: &[(&str, &str)]) -> compiler::Script {
    let files = files.iter().copied().collect();
    compiler::compile_with_modules(&units(source), "app/main.js", &files).unwrap()
}

#[test]
fn ordinary_completion_and_fresh_registry_per_execution() {
    let mut files = HashMap::from([
        (
            "app/state.js",
            "print('init');export let n=await 1;export function inc(){n++}",
        ),
        ("unused.js", "invalid javascript !"),
    ]);
    let input = units(
        "var calls=0; let a=import('./state.js'),b=import('./dir/../state.js');
        print(a===b,a instanceof Promise);
        Promise.all([a,b]).then(([one,two])=>{one.inc();gc();print(one===two,two.n,++calls)});
        Promise.resolve().then(()=>print('tick'));print('sync');42",
    );
    let mut script =
        compiler::compile_with_modules(&input, "app/nested/../main.js", &files).unwrap();
    script.set_source_url("diagnostics/only.js");
    files.clear();
    for _ in 0..2 {
        let (value, log) = run(&script, 100_000).unwrap();
        assert_eq!(value.to_string(), "42");
        assert_eq!(log, "false true\nsync\ntick\ninit\ntrue 2 1");
    }
}

#[test]
fn embedding_has_no_shell_globals_or_file_access() {
    let source = units(
        "let result={}; import('./dep').then(ns=>{result.answer=ns.x;result.host=ns.host}); result",
    );
    let files = HashMap::from([(
        "app/dep",
        "export const host=typeof print+':'+typeof load;export const x=await 42",
    )]);
    let script = embedding::compile_with_modules(&source, "app/main", &files).unwrap();
    let RuntimeValue::Object(result) = script.execute_value(20_000).unwrap() else {
        panic!("expected script object")
    };
    assert_eq!(result.get(&units("answer")).unwrap().to_string(), "42");
    assert_eq!(
        result.get(&units("host")).unwrap().to_string(),
        "undefined:undefined"
    );
}

#[test]
fn imported_code_sees_the_global_scope_but_not_the_callers_locals() {
    let script = compile(
        "let x=1; const log=n=>print('value',n); var visible=5;
        function start(x){let secret=3;return import('./worker')}
        start(9).then(ns=>{gc();print(x,visible,ns.read(),ns.here,typeof secret)})",
        &[(
            "app/worker",
            "log(x);x++;visible++;print(typeof secret);export const here=import.meta.url;
        export function read(){return x+visible}",
        )],
    );
    assert_eq!(
        run(&script, 100_000).unwrap().1,
        "value 1\nundefined\n2 6 8 app/worker undefined"
    );
}

#[test]
fn caller_and_source_limits_are_checked_before_execution() {
    let source = units("import('x')");
    let files = HashMap::from([("x", "export default 0")]);
    assert!(matches!(
        compiler::compile_with_modules(&source, "../invalid", &files),
        Err(modules::Error::InvalidSpecifier(_))
    ));
    let long = "x".repeat(4097);
    assert!(matches!(
        compiler::compile_with_modules(&source, "main", &HashMap::from([(long, "")])),
        Err(modules::Error::Limit)
    ));
    assert!(matches!(
        compiler::compile_with_modules(&units("import.meta"), "main", &files),
        Err(modules::Error::Parse { .. })
    ));
}

#[test]
fn absent_and_empty_maps_are_distinct() {
    let source = "import('./dep').catch(e=>print(e.name))";
    let plain = compiler::compile(&units(source)).unwrap();
    assert_eq!(run(&plain, 10_000).unwrap().1, "TypeError");
    assert_eq!(run(&compile(source, &[]), 10_000).unwrap().1, "Error");
}

type Case = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
);

const CASES: &[Case] = &[
    (
        "let shared=2;var seen=0;function request(shared){return import('./lib/state.js')}
         let a=request(8),b=import('./lib/../lib/state.js');print(a===b);
         Promise.resolve().then(()=>print('tick'));
         Promise.all([a,b]).then(async ([one,two])=>{
             print(one===two,one.n,seen);one.inc();gc();
             let ns=await one.load();print(ns.state===one,ns.n,shared)
         });print('entry')",
        &[
            ("app/lib/state.js","print('body');seen++;export let n=await shared; print('ready');
               export function inc(){n++; shared++}
               export function load(){import.meta.url='changed';return import('../again.js')}"),
            ("app/again.js","export * as state from './lib/state.js'; export {n} from './lib/state.js'"),
        ],
        "false\nentry\ntick\nbody\nready\ntrue 2 1\ntrue 3 3",
    ),
    (
        "let a=import('./a'),b=import('./b');
         Promise.all([a,b]).then(([left,right])=>print(left.other===right,right.read(),left.value))",
        &[
            ("app/a","import * as other from './b';export {other};export function inc(x){return x+1}
             export let value=await inc(other.start)"),
            ("app/b","import {value,inc} from './a';try{print(value)}catch(e){print(e.name)}
             export const start=await inc(2);export function read(){return value}"),
        ],
        "ReferenceError\ntrue 4 4",
    ),
    (
        "async function check(){
             for(let key of ['missing','parse','binding','bad']){
                 try{await import('./'+key)}catch(e){print(key,e.name)}
             }
             let first;try{await import('./bad')}catch(e){first=e}
             gc();try{await import('./bad')}catch(e){print(e===first,e.message)}
             print((await import('./ok')).value)
         }check();print('sync')",
        &[
            ("app/parse","export const = 3"),
            ("app/binding","import {absent} from './ok'"),
            ("app/bad","print('once');await 1;throw new RangeError('failed')"),
            ("app/ok","export const value=7"),
        ],
        "sync\nmissing Error\nparse SyntaxError\nbinding SyntaxError\nonce\nbad RangeError\ntrue failed\n7",
    ),
    (
        "function fail(){throw 'arg'}try{import(fail())}catch(e){print(e)}
         let p=import({toString(){print('convert');throw 9}});
         p.catch(e=>print('caught',e));import(Symbol()).catch(e=>print(e.name));
         let key={ [Symbol.toPrimitive](hint){print(hint);return './thenable'} };
         import(key).then(v=>print('value',v));print('sync')",
        &[("app/thenable","export function then(resolve){resolve(19)}")],
        "arg\nconvert\nstring\nsync\ncaught 9\nTypeError\nvalue 19",
    ),
    (
        "Promise.resolve().then(()=>import('./left')).then(ns=>ns.read()).then(print);
         print('start')",
        &[
            ("app/left","export async function read(){return (await import('../data')).answer}"),
            ("data","export const answer=await 42"),
        ],
        "start\n42",
    ),
    (
        "import('./waiting').then(()=>print('unreachable'));print('done');",
        &[("app/waiting","print('waiting'); await new Promise(()=>{});")],
        "done\nwaiting",
    ),
];

#[test]
fn script_callbacks_cycles_order_and_failures() {
    for &(source, files, expected) in CASES {
        assert_eq!(
            run(&compile(source, files), 100_000).unwrap().1,
            expected,
            "{source}"
        );
    }
}

#[path = "modules/fixture.rs"]
pub mod fixture;

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_script_imports() {
    for (i, &(source, files, _)) in CASES.iter().enumerate() {
        let mut graph = vec![("app/main.js", source)];
        graph.extend_from_slice(files);
        let native = fixture::native_entry(i, &graph, Some("app/main.js"));
        assert!(
            native.status.success() && native.stderr.is_empty(),
            "{source}: {native:?}"
        );
        let log = run(&compile(source, files), 100_000).unwrap().1;
        assert_eq!(
            String::from_utf8(native.stdout).unwrap().trim_end(),
            log,
            "{source}"
        );
    }
}

#[test]
fn source_work_callbacks_and_reactions_share_the_script_budget() {
    let dep = format!("{}export const n=await 1", " ".repeat(2048));
    let script = compile(
        "import('./dep').catch(()=>print('not a rejection')).then(ns=>print(ns.n))",
        &[("app/dep", &dep)],
    );
    for _ in 0..2 {
        assert!(matches!(run(&script, 500), Err(Error::BudgetExceeded(_))));
        assert_eq!(run(&script, 20_000).unwrap().1, "1");
    }
    let code = compile(
        "import('./dep').then(ns=>{print(ns.n);for(let i=0;i<64;++i)ns.inc()})",
        &[("app/dep", "export let n=1;export function inc(){++n}")],
    );
    let mut entered = false;
    let result = code.execute_value_with_output(1000, |_| entered = true);
    assert!(entered);
    assert!(matches!(result, Err(Error::BudgetExceeded(_))));
    assert_eq!(run(&code, 50_000).unwrap().1, "1");
}

#[test]
fn script_loader_is_lexical_and_does_not_leak_into_other_realms() {
    let script = compile(
        r#"let g=createGlobalObject();
      let foreign=g.eval("import('./dep')");
      print(foreign instanceof g.Promise,foreign instanceof Promise);
      foreign.catch(e=>print(e instanceof g.TypeError,e instanceof TypeError));
      const here=()=>eval("import('./dep')");
      Promise.all([here(),import('./dep')]).then(([a,b])=>print(a===b,a.owner===globalThis))"#,
        &[("app/dep", "print('local');export const owner=globalThis")],
    );
    assert_eq!(
        run(&script, 100_000).unwrap().1,
        "true false\ntrue false\nlocal\ntrue true"
    );
}

#[test]
fn callback_errors_stop_the_job_queue_and_do_not_poison_a_new_run() {
    let code = compile(
        "import('./m').then(ns=>print(ns.n),()=>print('unexpected rejection'))",
        &[("app/m", "await 0;print('body');export const n=7")],
    );
    let mut calls = Vec::new();
    let result = code.execute_value_with_output_result(20_000, |args| {
        calls.push(args[0].to_string());
        Err(Error::Unsupported {
            offset: 0,
            opcode: "output refused",
        })
    });
    assert!(matches!(
        result,
        Err(Error::Unsupported {
            opcode: "output refused",
            ..
        })
    ));
    assert_eq!(calls, ["body"]);
    assert_eq!(run(&code, 20_000).unwrap().1, "body\n7");
}

#[test]
fn caller_id_is_not_a_module_or_a_disk_path() {
    // The script and a module may occupy the same virtual location.
    let source = "import('./main.js').then(ns=>print(ns.id),e=>print(e.name))";
    let code = compile(
        source,
        &[("app/main.js", "export const id=import.meta.filename")],
    );
    assert_eq!(run(&code, 10_000).unwrap().1, "app/main.js");
    assert_eq!(run(&compile(source, &[]), 10_000).unwrap().1, "Error");
    let code = compile(
        "import('../../escape').catch(e=>print(e.name))",
        &[("escape", "print('unreachable')")],
    );
    assert_eq!(run(&code, 10_000).unwrap().1, "TypeError");
}
