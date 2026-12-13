// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{bytecode, compiler, parser};
use std::{path::PathBuf, process::Command};

const CASES: &[(&str, &str)] = &[
    (
        "let m=new WebAssembly.Memory({initial:1,maximum:2}), n=0;
         print(({}).grow?.(++n),n,m.grow?.(1),m?.grow?.(0));
         m.grow=null; print(m.grow?.(++n),n)",
        "undefined 0 1 2\nundefined 0",
    ),
    (
        "let n=0, m=new Map, s=new Set;
         function compute(x){n+=10;return x*3}
         print(s.getOrInsertComputed?.(++n,compute),n);
         print(m.getOrInsertComputed?.(++n,compute),n);
         print(m?.getOrInsertComputed?.(1,compute),n);
         m.getOrInsertComputed=undefined;
         print(m.getOrInsertComputed?.(++n,compute),n)",
        "undefined 0\n3 11\n3 11\nundefined 11",
    ),
    (
        "let i=0; print(null?.x.y[i++](), undefined?.[i++].x, null?.(i++).y, i);
         print(false?.valueOf(), 0?.valueOf(), ''?.length, false?.4:5);
         print(({default:7})?.default, [3]?.[0], 'abc'?.[1], ({}).missing?.())",
        "undefined undefined undefined 0\nfalse 0 0 5\n7 3 b undefined",
    ),
    (
        "let o={n:4,m(x){return this.n+x}}, k='m';
         print(o?.m(1),o.m?.(2),o?.[k]?.(3),o[k]?.(4),(o?.m)(5),(o?.[k])?.(6));
         let p=Object.create(o);p.n=10;print(p?.m(1),({p})?.p.m?.(2),(({p})?.p.m)(3))",
        "5 6 7 8 9 10\n11 12 13",
    ),
    (
        "let log='', a={n:7,m(x){log+='m';return this.n+x}}, b=a;
         function base(){log+='b';return a}
         function key(){log+='k';a=null;return 'm'}
         function arg(){log+='a';b.m=null;return 2}
         print(base()?.[key()]?.(arg()), log);
         print(base()?.[key()](arg()).x, b.m?.(arg()), log)",
        "9 bkam\nundefined undefined bkamb",
    ),
    (
        "let n=0, o={f:null,b:0};
         print(o?.f?.(++n).x,n);
         try{o?.f(++n)}catch(e){print(e.name,n)}
         try{o?.b?.(++n)}catch(e){print(e.name,n)}
         try{(null?.[n++])(++n)}catch(e){print(e.name,n)}
         try{(null?.x).y}catch(e){print(e.name,n)}
         try{o?.f.x}catch(e){print(e.name,n)}
         try{null.m?.(++n)}catch(e){print(e.name,n)}
         print((null?.x)?.(++n),n)",
        "undefined 0\nTypeError 1\nTypeError 2\nTypeError 3\nTypeError 3\nTypeError 3\nTypeError 3\nundefined 3",
    ),
    (
        "let n=0;function fail(){n++;throw 42}
         try{fail()?.x}catch(e){print(e,n)}
         try{({})?.[fail()]}catch(e){print(e,n)}
         try{({m:1}).m?.(fail())}catch(e){print(e,n)}
         try{print(t?.v)}catch(e){print(e.name)}
         let t=null;print(t?.[fail()]?.(fail()),n)",
        "42 1\n42 2\n42 3\nReferenceError\nundefined 3",
    ),
    (
        "let f=function(x){'use strict';return this===undefined && x===null};
         print(f?.(f=null), f?.(), (()=>()=>7)?.()?.(), undefined?.());
         let o={x:9,m(){'use strict';return this===undefined}};
         print((0,o.m)?.(), (o?.m)(), o?.m?.())",
        "true undefined 7 undefined\ntrue false false",
    ),
    (
        "let n=0, o={undefined:{x:5},m(a,b){return a+b}};
         print(o?.[null?.[n++]]?.x, o?.m?.(null?.x ?? 1, 2), n);
         print(null?.x ?? 4, o?.missing || 5, o?.m && 6);
         for(let v of [o,null,o])print(v?.m?.(n++,1),n)",
        "5 3 0\n4 5 6\n1 1\nundefined 1\n2 2",
    ),
    (
        "let n=0; let o={x:1,m(){n++}};
         print(delete null?.[n++],delete null?.m(),delete o.m?.(),n);
         print(delete o?.x, 'x' in o, delete (o?.['m']), 'm' in o);
         print(delete [1]?.length)",
        "true true true 1\ntrue false true false\nfalse",
    ),
    (
        "let n=0,a=[3]; print(a?.push?.(4),a.join?.('-'), 'abc'?.slice?.(1));
         a.push=undefined; print(a.push?.(n++), ({}).map?.(n++), ({}).call?.(n++), n);
         let b={n:5,map(x){return this.n+x}};print(b?.map?.(3),(b?.map)(4));
         try{null.map?.(n++)}catch(e){print(e.name,n)}
         try{(null?.map)(n++)}catch(e){print(e.name,n)}",
        "2 3-4 bc\nundefined undefined undefined 0\n8 9\nTypeError 0\nTypeError 1",
    ),
    (
        "let n=0,o={x:3,m(a,b){return this.x+a+b}};
         print(o?.m(...[1,2]), (o?.m)(...[2,3]),o.m?.(...[3,4]));
         print(null?.m(...[n++]),o.xs?.(...[n++]),n)",
        "6 8 10\nundefined undefined 0",
    ),
    (
        "let o={m:1};try{o?.m?.(2)}catch(e){print(e.message)}
         let a=[], k='push'; a[k]=undefined;print(a[k]?.(1),a.length)",
        "o?.m is not a function. (In 'o?.m?.(2)', 'o?.m' is 1)\nundefined 0",
    ),
    (
        "let n=0, a={p:{m(x){return {v:x}}}};
         print(a?.p.m?.(2)?.v,(a?.p.m)(3).v,(a?.p).m(4).v);
         let o=Object.create(null);print(o.hasOwnProperty?.(++n),n);
         let f=()=>null;print(f?.()?.x);try{f?.().x}catch(e){print(e.name)}
         try{(null?.m)(n++)?.x}catch(e){print(e.name,n)}",
        "2 3 4\nundefined 0\nundefined\nTypeError\nTypeError 1",
    ),
    (
        "function C(){this.x=4}let obj={C};print(new (obj?.C)().x, new C()?.x);
         let k=0;try{new (null?.C)(++k)}catch(e){print(e.name,k)}",
        "4 4\nTypeError 1",
    ),
];

fn compile(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|err| panic!("{err:?}\n{source}"))
}

fn run(source: &str) -> String {
    let mut lines = Vec::new();
    compile(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|err| panic!("{err:?}\n{source}"));
    lines.join("\n")
}

#[test]
fn references_and_effects() {
    for &(source, expected) in CASES {
        assert_eq!(run(source), expected, "{source}");
    }
}

#[test]
fn guards_precede_lookup_and_call() {
    let script = compile("let o=null; o?.[0]?.(1).x");
    let bytes = &script.bytecode().bytes;
    let mut ops = Vec::new();
    let mut pc = 0;
    while pc < bytes.len() {
        let inst = bytecode::decode_at(bytes, pc).unwrap();
        let name = inst.opcode().name;
        if matches!(name, "op_jundefined_or_null" | "op_get_by_val" | "op_call") {
            ops.push(name);
        }
        pc = inst.next_offset();
    }
    assert_eq!(
        ops,
        [
            "op_jundefined_or_null",
            "op_get_by_val",
            "op_jundefined_or_null",
            "op_call",
            "op_call",
            "op_get_by_val"
        ]
    );
    assert!(script.execute(100).unwrap().is_undefined());
}

#[test]
fn dynamic_intrinsic_is_not_a_missing_script_method() {
    let script = compile("let k='push'; [1][k]?.(2)");
    assert!(matches!(
        script.execute_value(1000),
        Err(jsc_rs::interpreter::Error::Unsupported { .. })
    ));
}

fn compare(source: &str) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let out = Command::new("timeout")
        .arg("15s")
        .arg(shell)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(
        run(source),
        String::from_utf8(out.stdout).unwrap().trim_end(),
        "{source}"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_optional_chaining() {
    for &(source, _) in CASES {
        compare(source);
    }
}

// Execute named sections of the pinned inputs verbatim in both
// engines. The full harnesses use eval, getters, proxies and shell intrinsics.
// Missing files or changed section boundaries must fail the test.
fn upstream(name: &str) -> String {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let i = source
        .find(start)
        .unwrap_or_else(|| panic!("missing {start}"));
    let j = source[i..]
        .find(end)
        .unwrap_or_else(|| panic!("missing {end}"));
    assert!(j > 0);
    &source[i..i + j]
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_optional_chaining() {
    let basic = upstream("optional-chaining.js");
    let check = section(
        &basic,
        "function shouldBe(",
        "function shouldThrowSyntaxError",
    );
    compare(
        &[
            check,
            section(&basic, "shouldBe(({}).i?.()", "shouldThrowTypeError("),
            section(&basic, "shouldBe(({ undefined:", "const o1"),
            section(&basic, "shouldBe(delete undefined", "shouldBe(eval"),
            section(
                &basic,
                "shouldBe(greet?.call",
                "shouldBe(greet?.hasOwnProperty",
            ),
        ]
        .concat(),
    );

    let coalesce = upstream("nullish-coalescing.js");
    let assertions = &coalesce[coalesce.find("shouldBe(null?.x ??").unwrap()..];
    assert_eq!(assertions.matches("shouldBe(").count(), 7);
    compare(&[check, assertions].concat());

    let conditions = upstream("optional-chaining-in-condition-context.js");
    compare(
        &[
            check,
            section(&conditions, "function testIf(", "// Edge cases: getters"),
            "let i=0;\n",
            section(
                &conditions,
                "shouldBe(testIf(null)",
                "shouldThrow(() => testMixed",
            ),
            section(&conditions, "// Primitive boxing", "// Getters"),
        ]
        .concat(),
    );

    let calls = upstream("optional-chaining-parenthesized-call.js");
    // These three files also fit the script grammar in full. The condition
    // stress file includes generators and async functions beyond this subset.
    for source in [&basic, &coalesce, &calls] {
        parser::parse(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    }
    compare(
        &[
            section(
                &calls,
                "function shouldBe(",
                "function shouldThrowTypeError",
            ),
            section(&calls, "function f()", "class Field"),
            section(&calls, "function testTailPosition", "function testNullish"),
            section(&calls, "function testNonNullish", "shouldBe(new Field"),
            section(&calls, "let clobbered", "const privateInstance"),
            section(&calls, "shouldBe(testTailPosition", "shouldThrowTypeError("),
            "} testNonNullish();",
        ]
        .concat(),
    );
}
