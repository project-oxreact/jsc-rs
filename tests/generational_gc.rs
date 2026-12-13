// SPDX-License-Identifier: BSD-3-Clause
//! Small VM traces with explicit safepoints. Compare observable reachability
//! and ordering, never native byte counts or which collection first frees a cell.
use jsc_rs::{compiler, interpreter::RuntimeValue};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        r#"
        const owner={x:null}, list=[], map=new Map(), symbol=Symbol("edge");
        function update(o,x) { o.x=x }
        function install() {
            const value={n:42};
            update(owner,value);
            list[2]={link:value};
            owner[symbol]={get(){return value}};
            map.set(value,{owner});
        }
        fullGC(); install(); edenGC(); edenGC();
        print(owner.x.n,list[2].link===owner.x,owner[symbol].get()===owner.x,map.get(owner.x).owner===owner);
        fullGC(); print(map.size);
    "#,
        "42 true true true\n1\n",
    ),
    (
        r#"
        const table=new WeakMap(), root={};
        fullGC();
        function add(){
            const middle={}, tail={n:42};
            tail.key=middle;
            table.set(middle,tail);
            table.set(root,middle);
            return new WeakRef(tail)
        }
        const ref=add();
        releaseWeakRefs(); edenGC(); edenGC(); fullGC();
        print(table.get(table.get(root)).n,ref.deref()===table.get(table.get(root)));
    "#,
        "42 true\n",
    ),
    (
        r#"
        const gate=Promise.withResolvers(), owner={};
        function* counter() {
            let n=40;
            yield ()=>++n;
            return owner.next()
        }
        async function work(){
            const it=counter();
            owner.next=it.next().value;
            const token=await gate.promise;
            edenGC();
            print(token===owner,owner.next(),it.next().value);
            return owner
        }
        fullGC();
        const result=work();
        result.then(x=>print(x===owner,x.next()));
        edenGC(); gate.resolve(owner); edenGC(); fullGC();
    "#,
        "true 41 42\ntrue 43\n",
    ),
    (
        r#"
        const registry=new FinalizationRegistry(v=>print("cleanup",v.n));
        fullGC();
        function add(){const x={};x.self=x;registry.register(x,{n:42})}
        add(); releaseWeakRefs(); edenGC(); fullGC(); fullGC();
        print("sync");
        Promise.resolve().then(()=>print("job"));
    "#,
        "sync\njob\ncleanup 42\n",
    ),
    (
        r#"
        const p=Promise.withResolvers();
        fullGC();
        async function run(){
            try {await p.promise}
            catch(e){edenGC(); print(e.message, typeof e.stack)}
            finally {print("finally")}
        }
        run();edenGC();p.reject(new Error("saved"));edenGC();
    "#,
        "saved string\nfinally\n",
    ),
];

fn line(output: &mut String, args: &[RuntimeValue]) {
    let values: Vec<_> = args.iter().map(|v| v.try_display(128).unwrap()).collect();
    output.push_str(&values.join(" "));
    output.push('\n');
}

fn run(source: &str) -> String {
    let script = compiler::compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut output = String::new();
    script
        .execute_value_with_output(200_000, |args| line(&mut output, args))
        .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    output
}

#[test]
fn old_to_young_writes_and_suspension() {
    for &(source, expected) in CASES {
        assert_eq!(run(source), expected, "{source}");
    }
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_handoffs_preserve_eden_edges() {
    for &(source, expected) in CASES {
        let script = compiler::compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut output = String::new();
        jsc_rs::baseline::execute_script_with_baseline_and_output(&script, 200_000, |args| {
            line(&mut output, args)
        })
        .unwrap();
        assert_eq!(output, expected, "{source}");
    }
}

#[test]
fn module_await_keeps_a_young_closure_and_live_binding() {
    use jsc_rs::modules::{self, Evaluation, HostValue};
    let files = std::collections::HashMap::from([
        (
            "main",
            "import {read} from './dep'; edenGC(); print(read());",
        ),
        (
            "dep",
            r#"
            const box={};
            function make(n){return ()=>++n}
            fullGC(); box.f=make(41); edenGC();
            await globalThis.gate;
            edenGC();export function read(){return box.f()}
        "#,
        ),
    ]);
    let vm = modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap()
        .into_evaluation(200_000, 32)
        .unwrap();
    vm.install_promise("gate").unwrap();
    let first = vm.resume(4).unwrap();
    assert!(matches!(first.evaluation, Evaluation::Pending));
    vm.collect_garbage().unwrap();
    vm.resolve("gate", HostValue::Undefined).unwrap();
    let mut output = String::new();
    let last = vm
        .resume_with_output(16, |args| line(&mut output, args))
        .unwrap();
    assert!(matches!(last.evaluation, Evaluation::Fulfilled(_)));
    assert_eq!(output, "42\n");
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn compare_eden_with_native() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for &(source, expected) in CASES {
        let out = Command::new(&native).args(["-e", source]).output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, expected.as_bytes(), "{source}");
        assert_eq!(out.stdout, run(source).as_bytes(), "{source}");
    }
}
