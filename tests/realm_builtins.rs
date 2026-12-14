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
    ("function round(x){return Math.ceil(x)}
      print(round(2.1)); let saved = Math.ceil;
      Math.ceil = function(x){return this === Math ? x+10 : 0};
      print(round(2), saved(2.1));
      print(Math.ceil((Math.ceil = saved, 1)), round(1.1));
      let alias = Math; alias.pow = (x,y)=>x+y; print(Math.pow(2,3))",
     "3\n12 3\n11 2\n5"),
    ("let old = Math; Math = { PI: 7, floor(x){return this.PI + x} };
      print(Math.PI, Math.floor(2), old.floor(2.5))", "7 9 2"),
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

const METHODS: &[(&str, &str)] = &[
    ("const g=createGlobalObject(), r=/a/g, copy=g.RegExp(r);gc();
      print(copy!==r,copy instanceof g.RegExp,copy.source,copy.flags,g.RegExp(copy)===copy);
      print(g.Symbol.name,g.Symbol.length,g.Symbol.for.name,g.Symbol.for instanceof g.Function);
      let trace='';
      const pattern={toString(){trace+='p';gc();return 'b'}};
      const flags={toString(){trace+='f';return 'i'}};
      const re=new g.RegExp(pattern,flags);print(trace,re.test('B'),re instanceof g.RegExp);
      try{g.RegExp(Symbol(),flags)}catch(e){print(trace,e instanceof g.TypeError)}
      String.fromCodePoint=g.String.fromCodePoint;Number.parseInt=g.parseInt;
      try{String.fromCodePoint(-1)}catch(e){print(e instanceof g.RangeError)}
      try{Number.parseInt(Symbol())}catch(e){print(e instanceof g.TypeError)}",
     "true true a g true\nSymbol 0 for true\npf true true\npf true\ntrue\ntrue"),
    ("const g=createGlobalObject(), token={};
      function report(e){print(e instanceof g.TypeError,e instanceof TypeError)}
      Promise.resolve({valueOf(){gc();return -6}}).then(g.Math.abs).then(print);
      Promise.resolve(Symbol()).then(g.Number).catch(report);
      Promise.resolve(Symbol()).then(g.Math.floor).catch(report);
      Promise.resolve(42).then(g.Int8Array).catch(report);
      Promise.resolve({toString(){throw token}}).then(g.String).catch(e=>print(e===token));
      Promise.resolve(65).then(g.String.fromCharCode).then(print);gc()",
     "6\ntrue false\ntrue false\ntrue false\ntrue\nA"),
    ("let g=createGlobalObject(),S=g.String,N=g.Number,t='';
      const x={[Symbol.toPrimitive](hint){gc();t+=hint;return '41'}};
      const a=new S(x),b=new N(x);print(a instanceof S,b instanceof N,a.valueOf(),b.valueOf(),t);
      print(S(x),N(x),g.Symbol(x).description,t);
      const v={toString(){return Symbol()}};
      for(const f of [()=>S(v),()=>new S(Symbol()),()=>g.Symbol(v),()=>N(Symbol())]){
        try{f()}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}
      }",
     "true true 41 41 stringnumber\n41 41 41 stringnumberstringnumberstring\ntrue false\ntrue false\ntrue false\ntrue false"),
    ("let g=createGlobalObject(),s=g.String,t='';
      function point(n){t+='a';return {valueOf(){gc();t+=n;return n}}}
      print(s.fromCharCode(65,66),s.fromCodePoint(0x1f600,67),s.fromCharCode().length);
      try{s.fromCodePoint(point(65),point(-1),point(67))}catch(e){print(e instanceof g.RangeError,t)}
      const f=s.fromCharCode;try{f(Symbol())}catch(e){print(e instanceof g.TypeError)}
      print(f===s.fromCharCode,f!==String.fromCharCode,f instanceof g.Function)",
     "AB 😀C 0\ntrue aaa65-1\ntrue\ntrue true true"),
    ("let g=createGlobalObject(),n=0;
      Object.prototype.read=g.String.prototype.valueOf;
      Number.prototype.format=g.Number.prototype.toString;
      Object.prototype.matchOne=g.RegExp.prototype.exec;
      print(new String('s').read(),(255).format({valueOf(){gc();return 16}}));
      let re=/a/g, result=re.matchOne({toString(){n++;return 'ba'}});gc();
      print(result[0],result.index,re.lastIndex,result instanceof g.Array,result instanceof Array);
      try{({}).matchOne({toString(){n++;return 'a'}})}catch(e){print(e instanceof g.TypeError,n)}
      try{(1).read()}catch(e){print(e instanceof g.TypeError)}
      try{(255).format(Symbol())}catch(e){print(e instanceof g.TypeError)}
      try{new g.RegExp('(')}catch(e){print(e instanceof g.SyntaxError,e instanceof SyntaxError)}",
     "s ff\na 1 2 true false\ntrue 1\ntrue\ntrue\ntrue false"),
    ("let g=createGlobalObject(),B=g.ArrayBuffer;
      print(new B({valueOf(){gc();return 4}}).byteLength);
      try{new B({valueOf(){return -2}})}catch(e){print(e instanceof g.RangeError)}
      let token=new TypeError();try{g.String({toString(){gc();throw token}})}catch(e){print(e===token,e instanceof g.Error)}
      try{g.Array.isArray((()=>{const p=Proxy.revocable([],{});p.revoke();return p.proxy})())}catch(e){print(e instanceof g.TypeError)}",
     "4\ntrue\ntrue false\ntrue"),
];

#[test]
fn borrowed_methods() {
    for &(source, expected) in METHODS {
        assert_eq!(output(source, 100_000), expected, "{source}");
    }
}

#[test]
fn cross_realm_regexp_reads_match_and_constructor() {
    // Recorded from the native shell: the other realm's `constructor` differs,
    // so a copy is made, and an own `constructor` of that realm is returned as is.
    let source = "const g=createGlobalObject();var p={[Symbol.match]:true,source:'a'};
        var r=g.RegExp(p);var q={[Symbol.match]:true,source:'b',flags:'g',constructor:g.RegExp};
        print(String(r),r===p,r instanceof g.RegExp,g.RegExp(q)===q,RegExp(q)===q)";
    assert_eq!(
        output(source, 100_000),
        "/a/ false true true false",
        "{source}"
    );
}

#[test]
fn a_borrowed_constructor_takes_the_new_target_prototype() {
    let source = "const g=createGlobalObject();function C(){}
        const b=Reflect.construct(g.ArrayBuffer,[2],C);
        print(b instanceof C, Object.getPrototypeOf(b)===C.prototype, b.byteLength)";
    assert_eq!(output(source, 100_000), "true true undefined");
}

#[test]
fn hooks_use_the_caller_budget_and_bounded_stack() {
    let source = "let g=createGlobalObject();g.Math.sqrt({valueOf(){let x=0;for(let i=0;i<100;i++)x++;return x}})";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value(1000),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(script.execute_value(50_000).unwrap().to_string(), "10");
    let recursive = "const g=createGlobalObject(); let x={valueOf(){return g.Math.abs(x)}};
       try{g.Math.abs(x)}catch(e){print(e.name)} print(g.Math.abs(-3))";
    assert_eq!(output(recursive, 100_000), "RangeError\n3");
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
    for &(source, _) in BUFFERS.iter().chain(NUMERIC).chain(METHODS) {
        compare(source, 100_000)
    }
}
#[test]
#[ignore = "requires WEBKIT_SOURCE, bounded NATIVE_JSC and timeout"]
fn pinned_builtin_errors() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let source =
        std::fs::read_to_string(root.join("JSTests/stress/dfg-cross-realm-builtin-error-realm.js"))
            .unwrap();
    compare(&format!("const testLoopCount=64;\n{source}"), 3_000_000);
    compare(&source, 300_000_000);
}
