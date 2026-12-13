// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::{self, compile};
use std::{env, path::PathBuf, process::Command};

fn native(source: &str) -> String {
    let native = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded native wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let result = Command::new(native)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(200_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

fn check(cases: &[(&str, &str)], live: bool) {
    for &(source, expected) in cases {
        if live {
            assert_eq!(native(source), expected, "{source}");
        }
        assert_eq!(output(source), expected, "{source}");
    }
}
const FROM: &[(&str, &str)] = &[
    (
        "print(typeof Iterator,Iterator.length,Iterator.from.name,Iterator.from.length,Iterator.prototype.constructor===Iterator);try{new Iterator()}catch(e){print(e instanceof TypeError)} class I extends Iterator{} let i=new I(); print(i instanceof Iterator,i[Symbol.iterator]()===i,Iterator.from(i)===i);",
        "function 0 from 1 true\ntrue\ntrue true true",
    ),
    (
        "let from=Iterator.from; for(let x of [[2].values(),new Set([4]).values(),new Map().entries(),(function*(){yield 1})()])print(from(x)===x,x instanceof Iterator); print([...from('🐈ab')].join(':'))",
        "true true\ntrue true\ntrue true\ntrue true\n🐈:a:b",
    ),
    (
        "let log='';let obj={get [Symbol.iterator](){log+='i';return function(){log+='I';return this}},get next(){log+='n';return function(){print(this===obj,arguments.length);return 42}}, get return(){log+='r';return function(){print(this===obj,arguments.length);return 5}}};let w=Iterator.from(obj);print(log,w instanceof Iterator,w!==obj);delete obj.next;print(w.next(1),w.return(2),log);delete obj.return;print(w.return().done);",
        "iIn true true\ntrue 0\ntrue 0\n42 5 iInr\ntrue",
    ),
    (
        "for(let x of [null,0,true,{[Symbol.iterator](){return 5}},{[Symbol.iterator]:1}])try{Iterator.from(x)}catch(e){print(e instanceof TypeError)} let w=Iterator.from({});try{w.next.call({})}catch(e){print(e instanceof TypeError)}",
        "true\ntrue\ntrue\ntrue\ntrue\ntrue",
    ),
];
#[test]
fn iterator_and_wrappers() {
    check(FROM, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_wrappers() {
    check(FROM, true)
}
