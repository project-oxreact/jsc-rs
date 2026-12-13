// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::compile,
    interpreter::{Error, RuntimeValue},
};
use std::process::Command;

fn output(source: &str, budget: usize) -> String {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(budget, |args| {
            assert!(lines.len() < 64);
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

fn compare(source: &str, budget: usize) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    let native = Command::new("timeout")
        .arg("20s")
        .arg(shell)
        .arg("-e")
        .arg(source)
        .output()
        .unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(
        output(source, budget),
        String::from_utf8(native.stdout).unwrap().trim_end(),
        "{source}"
    );
}

const CASES:&[(&str,&str)]=&[
("const T=Object.getPrototypeOf(Int8Array), p=Object.getPrototypeOf(Int8Array.prototype);
  print(T.name,T.length,T.prototype===p,p.constructor===T,Object.getPrototypeOf(T)===Function.prototype);
  for(const C of [Uint8Array,BigInt64Array,Float16Array]){
    class D extends C {}
    const a=new D(2);
    print(Object.getPrototypeOf(C)===T,Object.getPrototypeOf(C.prototype)===p,C.length,C.BYTES_PER_ELEMENT,D[Symbol.species]===D,a instanceof T,a instanceof D)
  }
  try{new T()}catch(e){print(e.name)}",
 "TypedArray 0 true true true\ntrue true 3 1 true true true\ntrue true 3 8 true true true\ntrue true 3 2 true true true\nTypeError"),
("class D extends Uint16Array { constructor(...a){super(...a);this.nt=new.target} }
  class E extends D{};let a=new E(...[[65537,2]]);gc();print(a.nt===E,a instanceof E,a[0],a[1],a.length);
  let b=Reflect.construct(D,[a.buffer,2,1],E);b[0]=4;print(b.nt===E,b instanceof E,a[1],b.buffer===a.buffer);
  let v=new Uint8Array(...[1,2]);print(v.length,v[0])",
 "true true 1 2 2\ntrue true 4 true\n1 0"),
("const g=createGlobalObject();class D extends g.BigUint64Array {}
  let a=new D([-1n]); print(a[0],a instanceof D,a instanceof g.BigUint64Array,a instanceof BigUint64Array);
  function C(){} C.prototype=42;
  const b=Reflect.construct(g.Uint8Array,[2],C);print(b instanceof Uint8Array,b instanceof g.Uint8Array);
  const p={};C.prototype=p;const c=Reflect.construct(Int8Array,[[12]],C);gc();
  print(Object.getPrototypeOf(c)===p,c[0],c instanceof C,c instanceof Int8Array)",
 "18446744073709551615 true true false\ntrue false\ntrue 12 true false"),
("let log=''; const target=new Proxy(function(){},{get(t,k){log+=k;throw 42}});
  for(const x of [-1,{},new ArrayBuffer(2)]){try{Reflect.construct(Uint16Array,[x,1],target)}
  catch(e){print(e===42,log,e instanceof RangeError)}log=''}",
 "false  true\ntrue prototype false\ntrue prototype false"),
];

#[test]
fn subclasses() {
    for &(source, expected) in CASES {
        assert_eq!(output(source, 200_000), expected, "{source}")
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_subclasses() {
    for &(source, _) in CASES {
        compare(source, 200_000)
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, bounded NATIVE_JSC and timeout"]
fn pinned_subclasses() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let source =
        std::fs::read_to_string(root.join("JSTests/stress/class-subclassing-typedarray.js"))
            .unwrap();
    compare(
        &format!("'use strict';const testLoopCount=32;\n{source}"),
        3_000_000,
    );
}
