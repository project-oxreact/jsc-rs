// SPDX-License-Identifier: BSD-3-Clause
//! VM async iteration intrinsics. Live comparisons require bounded NATIVE_JSC,
//! WEBKIT_RELEASE and WEBKIT_SOURCE pointing at the pinned checkout.
use jsc_rs::compiler::compile;
use std::{env, path::PathBuf, process::Command};

fn run(source: &str) -> String {
    let script = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|err| panic!("{source}\n{err:?}"));
    let mut lines = vec![];
    script
        .execute_value_with_output(250_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|err| panic!("{source}\n{lines:?}: {err:?}"));
    lines.join("\n")
}

fn native(source: &str) -> String {
    let native = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let output = Command::new("timeout")
        .arg("45s")
        .arg(native)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["--useExplicitResourceManagement=1", "-e", source])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{source}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

const DISPOSE: &[(&str,&str)] = &[
    (
        "async function* f(){yield 1}
let a=f(),p=Object.getPrototypeOf(f.prototype),i=Object.getPrototypeOf(p),s=Symbol.asyncIterator,d=Symbol.asyncDispose;
print(Object.getPrototypeOf(a)===f.prototype,Object.getPrototypeOf(i)===Object.prototype,i[s].call(42),a[s]()===a);
for(let k of [s,d]){let desc=Object.getOwnPropertyDescriptor(i,k);print(desc.writable,desc.enumerable,desc.configurable,desc.value.name,desc.value.length)}
let g=createGlobalObject();let j=g.eval('Object.getPrototypeOf(Object.getPrototypeOf((async function*(){}).prototype))');
print(i!==j,i[d]!==j[d],g.Symbol.asyncDispose===d);
let r=j[d].call({return:1});print(r instanceof g.Promise,r instanceof Promise);
r.catch(e=>print(e instanceof g.TypeError,e instanceof TypeError))",
        "true true 42 true\ntrue false true [Symbol.asyncIterator] 0\ntrue false true [Symbol.asyncDispose] 0\ntrue true true\ntrue false\ntrue false",
    ),
    (
        "async function* gen(){try{yield 1}finally{await 0;print('finally')}}
let it=gen(),d=it[Symbol.asyncDispose];
it.next().then(x=>print(x.value));it[Symbol.asyncDispose]().then(x=>print('closed',x));
let obj={get return(){print('get');return function(){print(this===obj,arguments.length);return {then(f){gc();f(42)}}}}};
d.call(obj).then(v=>print('fulfilled',v));
for(let v of [undefined,null])d.call({return:v}).then(x=>print('absent',x));
d.call({get return(){throw 7}}).catch(e=>print('get',e));
d.call({return(){throw 8}}).catch(e=>print('call',e));
d.call({return(){return Promise.reject(9)}}).catch(e=>print('await',e));
print('sync')",
        "get\ntrue 0\nsync\nabsent undefined\nabsent undefined\nget 7\ncall 8\n1\nawait 9\nfinally\nfulfilled undefined\nclosed undefined",
    ),
];

fn check(cases: &[(&str, &str)], live: bool) {
    for &(source, expected) in cases {
        if live {
            assert_eq!(native(source), expected, "native {source}");
        }
        assert_eq!(run(source), expected, "{source}");
    }
}

#[test]
fn async_iterator_prototype() {
    check(DISPOSE, false);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_async_iterator_prototype() {
    check(DISPOSE, true);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_SOURCE and WEBKIT_RELEASE"]
fn pinned_async_dispose() {
    let root = PathBuf::from(env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for suffix in ["", "-return-argument", "-return-null"] {
        let file = format!("asynciterator-prototype-symbol-async-dispose{suffix}.js");
        let source = std::fs::read_to_string(root.join(&file)).unwrap();
        let reference = native(&source);
        // The last block uses a separate grammar proposal. Compare every
        // disposal case here and run the original file in the native shell.
        let script = if suffix == "-return-null" {
            let (script, syntax) = source
                .split_once("// await using with")
                .expect("pinned boundary");
            assert!(syntax.contains("await using x = iter"));
            script
        } else {
            &source
        };
        assert_eq!(run(script), reference, "{file}");
    }
}

const SYNC: &[(&str,&str)] = &[
    (
        "let source={[Symbol.iterator](){return this},
get next(){print('lookup');return function(v){gc();print('next',arguments.length,v);return {value:Promise.resolve(1)}}},
throw(v){print('throw',arguments.length,v);return {value:Promise.resolve(2)}},
return(v){print('return',arguments.length,v);return {done:true,value:Promise.resolve(3)}}};
async function* gen(){yield* source}
async function f(){let it=gen();print((await it.next()).value);gc();print((await it.throw(7)).value);let r=await it.return(8);print(r.value,r.done)}
f().catch(e=>print(e.name))",
        "lookup\nnext 1 undefined\n1\nthrow 1 7\n2\nreturn 1 8\n3 true",
    ),
    (
        "let src={[Symbol.iterator](){return this},next(){return {value:1}},
get return(){print('close');return function(){print(arguments.length);throw 44}}};
async function* gen(){yield* src}
let it=gen();it.next().then(()=>it.throw(2)).catch(e=>print(e));
async function run(){try{for await(let x of src){gc();break}}catch(e){print('break',e)}}
run()",
        "close\n0\nclose\n0\nbreak 44\n44",
    ),
];

#[test]
fn async_from_sync() {
    check(SYNC, false);
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_async_from_sync() {
    check(SYNC, true);
}

fn pinned(name: &str) -> String {
    let root = PathBuf::from(env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    std::fs::read_to_string(root.join(format!("{name}.js"))).unwrap()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_SOURCE and WEBKIT_RELEASE"]
fn pinned_async_from_sync() {
    for suffix in [
        "prototype-next-rejected-close-sync-iter",
        "prototype-throw-close-sync-iter",
        "prototype-throw-rejected-close-sync-iter",
        "close-on-rejection-throwing-return",
        "done-rejected-no-close",
    ] {
        let source = pinned(&format!("async-from-sync-iterator-{suffix}"));
        let expected = native(&source);
        assert_eq!(run(&source), expected, "{suffix}");
    }
}

#[path = "async_iteration/from.rs"]
mod from;
