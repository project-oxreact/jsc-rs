// SPDX-License-Identifier: BSD-3-Clause
//! Subclassing and derived construction of `DataView`: `class extends DataView` with implicit
//! and explicit `super`, `new.target` and its prototype, `Reflect.construct`, other realms, the
//! prototype accessors and `ArrayBuffer.isView`, including for views whose buffer is detached.
//! Every expected output is what the pinned native shell prints. The live tests compare the real
//! shell with it and run the pinned JSTests/stress/array-buffer-is-view.js.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_SOURCE=<WebKit checkout> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test dataview_subclass -- --include-ignored
//! ```

use jsc_rs::{
    compiler::compile,
    interpreter::{Error, RuntimeValue},
};
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("dataview_subclass/corpus.js");
const GOLDEN: &str = include_str!("dataview_subclass/corpus.golden");

/// The shared definitions of the programs this engine refuses, and the programs themselves, one
/// per line. Each prints something natively.
const REFUSED_PRELUDE: &str = include_str!("dataview_subclass/refused.js");
const REFUSED: &str = include_str!("dataview_subclass/refused.cases");

fn output(source: &str, budget: usize) -> String {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(budget, |args| {
            assert!(lines.len() < 512);
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| {
            if let Error::Thrown {
                value: RuntimeValue::Object(o),
                offset,
            } = &e
            {
                let get = |key: &str| {
                    o.get(&key.encode_utf16().collect::<Vec<_>>())
                        .unwrap()
                        .to_string()
                };
                panic!("{lines:?} {offset} {} {}", get("name"), get("message"));
            }
            panic!("{lines:?} {e:?}")
        });
    lines.join("\n")
}

fn native(args: &[&str]) -> String {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    let native = Command::new("timeout")
        .arg("120s")
        .arg(shell)
        .args(args)
        .output()
        .unwrap();
    assert!(native.status.success(), "{native:?}");
    String::from_utf8(native.stdout).unwrap()
}

fn compare(source: &str, budget: usize) {
    assert_eq!(
        output(source, budget),
        native(&["-e", source]).trim_end(),
        "{source}"
    );
}

const CASES: &[(&str, &str)] = &[
    (
        r#"const b=new ArrayBuffer(16);new Uint8Array(b).set([1,2,3,4,5,6,7,8]);
class D extends DataView{}
class E extends DataView{constructor(x,y){super(x,y);this.nt=new.target===E}}
const d=new D(b,2,4),e=new E(b,1);
print(d instanceof D,d instanceof DataView,Object.getPrototypeOf(D)===DataView,d.byteOffset,d.byteLength,d.buffer===b,d.getUint8(0),d.getUint16(0),d.getUint16(0,true));
print(e.nt,e.byteOffset,e.byteLength,e.getInt8(1));
d.setUint8(0,9);print(new Uint8Array(b)[2],ArrayBuffer.isView(d),ArrayBuffer.isView(e),Object.prototype.toString.call(d));
try{new D()}catch(x){print(x.name,x.message)}
try{new D({})}catch(x){print(x.name,x.message)}
try{D(b)}catch(x){print(x.name)}"#,
        r#"true true true 2 4 true 3 772 1027
true 1 15 3
9 true true [object DataView]
TypeError DataView constructor requires at least one argument.
TypeError Expected ArrayBuffer for the first argument.
TypeError"#,
    ),
    (
        r#"const b=new ArrayBuffer(8),o=createGlobalObject();class D extends DataView{}
const u=new Uint8Array(4),v=new D(b),w=new o.DataView(new o.ArrayBuffer(8));
print(ArrayBuffer.isView(v),ArrayBuffer.isView(w),o.ArrayBuffer.isView(v),ArrayBuffer.isView(b),ArrayBuffer.isView(),ArrayBuffer.isView({buffer:b,byteLength:8,byteOffset:0}));
b.transfer();
print(ArrayBuffer.isView(v),v.buffer===b);
for(const k of ['byteLength','byteOffset']){try{v[k]}catch(x){print(x.name,x.message)}}
try{v.getInt8(0)}catch(x){print(x.name)}
const t=new Uint8Array(4);t.buffer.transfer();print(ArrayBuffer.isView(t),ArrayBuffer.isView(new SharedArrayBuffer(4)))"#,
        r#"true true true false false false
true true
TypeError Underlying ArrayBuffer has been detached from the view or out-of-bounds
TypeError Underlying ArrayBuffer has been detached from the view or out-of-bounds
TypeError
true false"#,
    ),
    (
        r#"const b=new ArrayBuffer(8);function F(){}F.prototype={marker:1};
const d=Reflect.construct(DataView,[b,2],F);
print(Object.getPrototypeOf(d)===F.prototype,d.marker,d instanceof DataView,ArrayBuffer.isView(d));
function G(){}G.prototype=7;const e=Reflect.construct(DataView,[b],G);
print(Object.getPrototypeOf(e)===DataView.prototype,e.byteLength);
const o=createGlobalObject();function H(){}H.prototype=7;
const f=Reflect.construct(o.DataView,[b],H),g=Reflect.construct(DataView,[b],new o.Function());
print(Object.getPrototypeOf(f)===o.DataView.prototype,Object.getPrototypeOf(g)===o.DataView.prototype,f instanceof DataView);
class X extends o.DataView{}const x=new X(new o.ArrayBuffer(4),1);
print(x instanceof X,x instanceof DataView,x.byteLength,ArrayBuffer.isView(x));
class D extends DataView{}const h=Reflect.construct(DataView,[b,1],D),i=Reflect.construct(D,[b,1],DataView);
print(h instanceof D,i instanceof D,i instanceof DataView)"#,
        r#"true 1 false true
true 8
false false true
true false 3 true
true false true"#,
    ),
    (
        r#"const b=new ArrayBuffer(8);let L=[];
const F=function(){}.bind();Object.setPrototypeOf(F,{get prototype(){L.push('proto');return{}}});
const n=(l,v)=>({valueOf(){L.push(l);return v}});
for(const a of [[b,n('o',1),n('l',2)],[b,n('o',99),n('l',2)],[b,1,n('l',99)],[]]){
  try{Reflect.construct(DataView,a,F)}catch(e){L.push(e.name)}L.push('|')}
print(L.join());
const c=new ArrayBuffer(8,{maxByteLength:16});
const G=function(){}.bind();Object.setPrototypeOf(G,{get prototype(){c.resize(2);return{}}});
try{Reflect.construct(DataView,[c,1,4],G)}catch(e){print(e.name,e.message)}
c.resize(8);try{Reflect.construct(DataView,[c,4],G)}catch(e){print(e.name,e.message)}
const K=function(){}.bind();Object.setPrototypeOf(K,{get prototype(){b.transfer();return{}}});
try{Reflect.construct(DataView,[b,1,2],K)}catch(e){print(e.name,e.message)}
class E extends DataView{getInt8(i){return 100+i}get byteLength(){return -1}get byteOffset(){return super.byteOffset+1}}
const e=new E(new ArrayBuffer(4),2);print(e.getInt8(1),e.byteLength,e.byteOffset,e.getUint8(0));
try{Object.create(DataView.prototype).byteLength}catch(x){print(x.name,x.message)}"#,
        r#"o,l,proto,|,o,RangeError,|,l,RangeError,|,TypeError,|
RangeError Length out of range of buffer
RangeError byteOffset exceeds source ArrayBuffer byteLength
TypeError Buffer is already detached
101 -1 3 0
TypeError DataView.prototype.byteLength expects |this| to be a DataView object"#,
    ),
    (
        r#"const P=DataView.prototype,b=new ArrayBuffer(8),o=createGlobalObject();
const d=Object.getOwnPropertyDescriptor(P,'setInt16');
print(typeof P.getInt8,d.value.name,d.value.length,d.writable,d.enumerable,d.configurable,Reflect.ownKeys(P).slice(0,2).join(),Reflect.ownKeys(P).length);
class E extends DataView{getInt8(i){return super.getInt8(i)+100}}
const e=new E(b);Reflect.apply(P.setInt16,e,[0,258]);
print(e.getInt8(0),Reflect.apply(P.getInt8,e,[1]),P.getUint8.call(e,0),P.getInt16.bind(e)(0));
e.setBigInt64(0,-2n);print(e.getBigUint64(0),e.getBigInt64(0,true));
for(const f of [()=>P.getInt8.call({},0),()=>P.setBigInt64.call(1,0,1n),()=>o.DataView.prototype.getInt8.call(e,99),()=>e.setBigInt64(0,1)])
  try{f()}catch(x){print(x.name,x.message,x.constructor===o.TypeError||x.constructor===o.RangeError)}
const od=new o.DataView(new o.ArrayBuffer(4));od.setUint8(1,7);
print(P.getUint8.call(od,1),o.DataView.prototype.getUint8.call(e,0),P.getUint8===o.DataView.prototype.getUint8);
const g=P.getInt32;delete P.getInt32;
try{e.getInt32(0)}catch(x){print(x.name,x.message)}
P.getInt32=g;print(e.getInt32(0));"#,
        r#"function setInt16 2 true false true getInt8,getUint8 27
101 2 1 258
18446744073709551614 -72057594037927937
TypeError Receiver of DataView method must be a DataView false
TypeError Receiver of DataView method must be a DataView false
RangeError Out of bounds access true
TypeError Invalid argument type in ToBigInt operation false
7 255 false
TypeError e.getInt32 is not a function. (In 'e.getInt32(0)', 'e.getInt32' is undefined)
-1"#,
    ),
];

#[test]
fn subclasses() {
    for &(source, expected) in CASES {
        assert_eq!(output(source, 400_000), expected, "{source}")
    }
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let out = output(CORPUS, 40_000_000);
    let want = GOLDEN.trim_end();
    assert_eq!(out.lines().count(), want.lines().count());
    for (index, (got, want)) in out.lines().zip(want.lines()).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(want.lines().count() > 100);
}

/// The corpus has to reach every part of the derived construction, not only agree with itself.
#[test]
fn the_corpus_covers_the_construction_paths() {
    for needle in [
        "extends DataView",
        "new.target",
        "Reflect.construct",
        "createGlobalObject",
        "ArrayBuffer.isView",
        "transfer()",
        "resize(",
        "get prototype",
        "super.byteLength",
    ] {
        assert!(CORPUS.contains(needle), "{needle}");
    }
}

#[test]
fn subclasses_share_budget() {
    let src =
        "class D extends DataView{} const b=new ArrayBuffer(8); for(let i=0;i<1e6;++i)new D(b,1)";
    let script = compile(&src.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value(5_000),
        Err(Error::BudgetExceeded(_))
    ));
    let src = "class D extends DataView{} const b=new ArrayBuffer(8); let n=0; for(let i=0;i<200;++i)n+=new D(b,1).byteLength; n";
    let script = compile(&src.encode_utf16().collect::<Vec<_>>()).unwrap();
    script.execute_value(1_000_000).unwrap();
}

/// What this engine cannot yet do is refused, never answered: a proxy over a view.
#[test]
fn unsupported_paths_fail_explicitly() {
    let cases: Vec<&str> = REFUSED.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(cases.len(), 1);
    for case in cases {
        let source = format!("{REFUSED_PRELUDE}{case}\n");
        let script = compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap_or_else(|e| panic!("{case}: {e:?}"));
        assert!(
            matches!(
                script.execute_value(10_000_000),
                Err(Error::Unsupported { .. })
            ),
            "{case}"
        );
    }
    for source in [
        "ArrayBuffer.isView(new Proxy(new DataView(new ArrayBuffer(8)), {}))",
        "ArrayBuffer.isView(new Proxy(new Uint8Array(1), {}))",
    ] {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(
            matches!(
                script.execute_value(100_000),
                Err(Error::Unsupported { .. })
            ),
            "{source}"
        );
    }
}

fn temporary(name: &str, source: &str) -> std::path::PathBuf {
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_dataview_subclass_{}_{name}.js",
        std::process::id()
    ));
    std::fs::write(&file, source).expect("write the program");
    file
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_subclasses() {
    for &(source, _) in CASES {
        compare(source, 400_000)
    }
}

/// The recorded output is what the pinned shell prints today, so it cannot rot.
#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_corpus() {
    let file = temporary("corpus", CORPUS);
    let printed = native(&[file.to_str().unwrap()]);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(printed, GOLDEN, "the recorded output is stale");
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_runs_what_this_engine_refuses() {
    for case in REFUSED.lines().filter(|l| !l.is_empty()) {
        let file = temporary("refused", &format!("{REFUSED_PRELUDE}{case}\n"));
        let printed = native(&[file.to_str().unwrap()]);
        std::fs::remove_file(&file).unwrap();
        assert!(!printed.is_empty(), "{case}");
    }
    for source in [
        "print(ArrayBuffer.isView(new Proxy(new DataView(new ArrayBuffer(8)), {})))",
        "print(ArrayBuffer.isView(new Proxy(new Uint8Array(1), {})))",
    ] {
        assert_eq!(native(&["-e", source]).trim_end(), "false");
    }
}

/// The pinned stress file, with the proxy over a typed array, which the proxy implementation
/// refuses, left out. The loops are shortened.
#[test]
#[ignore = "requires WEBKIT_SOURCE, bounded NATIVE_JSC and timeout"]
fn pinned_array_buffer_is_view() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let source =
        std::fs::read_to_string(root.join("JSTests/stress/array-buffer-is-view.js")).unwrap();
    let proxy = "    [ new Proxy(new Uint8Array(1), {}), false ],\n";
    assert!(source.contains(proxy));
    let source = source.replace(proxy, "").replace("1e4", "30");
    assert!(source.contains("class DerivedDataView extends DataView"));
    compare(
        &format!("'use strict';\n{source}\nprint('done')"),
        5_000_000,
    );
}
