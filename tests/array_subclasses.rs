// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let A=Array,a=A(2),b=new A('4'),c=Array.call({},3,5);
         print(A===globalThis.Array,A===a.constructor,A.prototype===Object.getPrototypeOf(b),A===Array.prototype.constructor);
         print(typeof A,A.name,A.length,A instanceof Function,Array.isArray(Array.prototype),Array.prototype instanceof Array);
         print(a.length,0 in a,b.length,b[0],c.join(),a instanceof A,[] instanceof A);gc();
         let is=A.isArray;print(is(a),is({}),A===Array)",
        "true true true true\nfunction Array 1 true true false\n2 false 1 4 3,5 true true\ntrue false true",
    ),
    (
        "function flags(o,k){let d=Object.getOwnPropertyDescriptor(o,k);print(d.writable,d.enumerable,d.configurable)}
         flags(globalThis,'Array');flags(Array,'prototype');flags(Array,'name');flags(Array,'length');flags(Array.prototype,'constructor');
         let d=Object.getOwnPropertyDescriptor(Array,Symbol.species);
         print(Array[Symbol.species]===Array,d.enumerable,d.configurable,d.set===undefined,d.get.length,d.get.name,d.get.call(5))",
        "true false true\nfalse false false\nfalse false true\nfalse false true\ntrue false true\ntrue false true true 0 get [Symbol.species] 5",
    ),
    (
        "let A=Array;for(let x of [-1,1.5,NaN,Infinity,4294967296])try{new A(x)}catch(e){print(e.name,e.message)}
         print(A(-0).length,A(4294967295).length,A(null)[0],A(true)[0],A(2n)[0]===2n);
         print(Array(...[3]).length,new Array(...[4,5]).join(),new [].constructor(2).length)",
        "RangeError Array length must be a positive integer of safe magnitude.\nRangeError Array length must be a positive integer of safe magnitude.\nRangeError Array length must be a positive integer of safe magnitude.\nRangeError Array length must be a positive integer of safe magnitude.\nRangeError Array length must be a positive integer of safe magnitude.\n0 4294967295 null true true\n3 4,5 2",
    ),
    (
        "class A extends Array{tag='a';sum(){return this[0]+this[1]}}
         class B extends A{constructor(...xs){super(...xs);this.target=new.target}}
         let b=new B(2,3);fullGC();print(b instanceof B,b instanceof A,b instanceof Array,Array.isArray(b),b.tag,b.sum(),b.target===B);
         print(Object.getPrototypeOf(B)===A,Object.getPrototypeOf(A)===Array,B[Symbol.species]===B,B.isArray(b));
         print(b.push(7),b.join(),Object.keys(b).join())",
        "true true true true a 5 true\ntrue true true true\n3 2,3,7 0,1,2,tag,target",
    ),
    (
        "let Base=Array;let C=class extends Base{};
         let a=new C(5);a[2]=6;let d=Object.getOwnPropertyDescriptor(a,'length');
         print(a.length,d.writable,d.enumerable,d.configurable,0 in a,Object.keys(a).join());
         Object.defineProperty(a,'3',{value:9,configurable:false});a.length=1;print(a.length,a[3],a[2],a.constructor===C);
         try{new C(-2)}catch(e){print(e.name)}",
        "5 true false false false 2\n4 9 6 true\nRangeError",
    ),
    (
        "function F(){}let a=Reflect.construct(Array,[1,2],F);print(Array.isArray(a),a instanceof F,a instanceof Array,a.length,a[1]);
         F.prototype=3;let b=Reflect.construct(Array,[2],F);print(b instanceof Array,0 in b);
         let o=Reflect.construct(function(){this.v=new.target},[],Array);print(o instanceof Array,Array.isArray(o),o.v===Array);
         let x=Object.create(Array.prototype);print(x instanceof Array,Array.isArray(x))",
        "true true false 2 2\ntrue false\ntrue false true\ntrue false",
    ),
    (
        "let A=Array;let old=A.prototype;let replacement=function Fake(){};Array.prototype.constructor=replacement;
         print([].constructor===replacement,A===Array,[] instanceof A);delete old.constructor;gc();print(Array===A,Array.prototype===old);
         function f(Array){class D extends Array{}return new D().x}print(f(class {x=8}))",
        "true true true\ntrue true\n8",
    ),
];

fn script(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{lines:?} {e:?}"));
    lines.join("\n")
}

#[test]
fn array_subclasses() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn shell_array_constructor() {
    let source = "class A extends Array{}let a=new A(2);gc();print(a instanceof Array,a.constructor===A,0 in a)";
    let result = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{result:?}"
    );
    assert_eq!(result.stdout, b"true true false\n");
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_arrays() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let result = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{source}\n{result:?}"
        );
        assert_eq!(
            output(source),
            String::from_utf8(result.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
