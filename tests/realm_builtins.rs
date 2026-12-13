// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::compile,
    interpreter::{Error, RuntimeValue},
};
use std::process::Command;

const BUFFERS: &[(&str, &str)] = &[
    ("const a=new Uint8Array(2),d=new DataView(new ArrayBuffer(2));
      print(a.constructor===Uint8Array,a.buffer.constructor===ArrayBuffer,Object.getPrototypeOf(a)===Uint8Array.prototype);
      print(d.constructor===DataView,Object.getPrototypeOf(d)===DataView.prototype,Uint8Array.BYTES_PER_ELEMENT,BigInt64Array.BYTES_PER_ELEMENT);
      print(a.toReversed().constructor===Uint8Array,DataView.BYTES_PER_ELEMENT,d.BYTES_PER_ELEMENT)", "true true true\ntrue true 1 8\ntrue 1 undefined"),
    ("const g=createGlobalObject(), C=g.Int8Array,B=g.ArrayBuffer;
      const a=new C([1,255]),b=new B(4);gc();
      print(C===g.Int8Array,C!==Int8Array,C instanceof g.Function,C instanceof Function,C.length);
      print(a[0],a[1],a.constructor===C,a.buffer instanceof B,a instanceof C,a instanceof Int8Array);
      print(b.byteLength,b.constructor===B,b instanceof ArrayBuffer,Object.getPrototypeOf(b)===B.prototype);
      print(Object.getPrototypeOf(a)===C.prototype, Object.getPrototypeOf(C)===Object.getPrototypeOf(g.Uint32Array),
        Object.getPrototypeOf(C).prototype===Object.getPrototypeOf(C.prototype),g.Float64Array.BYTES_PER_ELEMENT)",
     "true true true false 3\n1 -1 true true true false\n4 true false true\ntrue true true 8"),
    ("let g=createGlobalObject(),b=new ArrayBuffer(4),a=new g.Uint8Array(b),d=new g.DataView(b);
      a[1]=42;gc();print(d.getUint8(1),d.buffer===b,a.buffer===b,d instanceof g.DataView,g.ArrayBuffer.isView(d));
      const B=g.ArrayBuffer,C=g.Uint8Array;g.ArrayBuffer=null;g.Uint8Array=null;gc();
      print(new C(1).buffer instanceof B,new C(1) instanceof C,new B(2).byteLength)",
     "42 true true true true\ntrue true 2"),
    ("const g=createGlobalObject(),C=g.Int8Array,B=g.ArrayBuffer;
      for(const f of [()=>new C(-1),()=>new B(-1),()=>C(1),()=>B(),()=>new g.DataView({}),()=>new C(Symbol())]){
        try{f()}catch(e){print(e.name,e instanceof g.Error,e instanceof Error)}
      }",
     "RangeError true false\nRangeError true false\nTypeError true false\nTypeError true false\nTypeError true false\nTypeError true false"),
];

const NUMERIC: &[(&str, &str)] = &[
    ("const g=createGlobalObject(),m=g.Math,f=m.abs;gc();
      print(m!==Math,m instanceof g.Object,f!==Math.abs,f instanceof g.Function,f.name,f.length,m.pow.length);
      print(m.PI===Math.PI,m.sqrt(16),m.pow(3,2),m.clz32(1),m.hypot(3,4),m.trunc(-3.4),m.imul(2,3));
      print(g.parseInt===g.Number.parseInt,g.parseFloat===g.Number.parseFloat,g.parseInt!==parseInt,g.isNaN!==g.Number.isNaN);
      print(g.parseFloat('1.5x'),g.parseInt('17',8),g.isFinite('1'),g.isNaN('a'),f(-5))",
     "true true true true abs 1 2\ntrue 4 9 31 5 -3 6\ntrue true true true\n1.5 15 true true 5"),
    ("let g=createGlobalObject(), s=Symbol('x'), x={valueOf(){return 3},toString(){return '14'}};
      for(const f of [g.Math.abs,g.Math.sin,g.Math.fround,g.parseInt,g.parseFloat,g.isFinite,g.isNaN]){
        try{f(s)}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}
      }
      print(g.Math.abs(x),g.parseInt(x),g.isNaN(x),g.isFinite(x))",
     "true false\ntrue false\ntrue false\ntrue false\ntrue false\ntrue false\ntrue false\n3 14 false true"),
    ("let g=createGlobalObject(),trace='',M=g.Math;
      function arg(n){trace+='a'+n;return {[Symbol.toPrimitive](hint){gc();trace+=hint+n;return n}}}
      print(M.pow(arg(2),arg(3)),trace);trace='';
      print(g.parseInt(arg(11),arg(2)),trace);trace='';
      try{M.pow(Symbol(),arg(7))}catch(e){print(e instanceof g.TypeError,trace)}
      let token={};try{M.sqrt({get valueOf(){throw token}})}catch(e){print(e===token)}
      try{g.isFinite({valueOf(){return {}},toString(){return {}}})}catch(e){print(e instanceof g.TypeError)}
      const saved=M.abs;M.abs=()=>0;gc();print(saved(-9),M.abs(-9))",
     "8 a2a3number2number3\n3 a11a2string11number2\ntrue a7\ntrue\ntrue\n9 0"),
    ("let g=createGlobalObject(); Math.floor=g.Math.floor;try{Math.floor(Symbol())}catch(e){print(e instanceof g.TypeError)}
      const f=g.Math.abs;let x={valueOf(){return 4}};print(f(x),f(-2,Symbol()),g.Math.pow(2,3,Symbol()))",
     "true\n4 2 8"),
];

#[test]
fn numeric_functions() {
    for &(source, expected) in NUMERIC {
        assert_eq!(output(source, 100_000), expected, "{source}");
    }
}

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

#[test]
fn buffer_constructors() {
    for &(source, expected) in BUFFERS {
        assert_eq!(output(source, 100_000), expected, "{source}");
    }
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

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_builtins() {
    for &(source, _) in BUFFERS.iter().chain(NUMERIC) {
        compare(source, 100_000)
    }
}
