// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let M=Map,S=Set;let m=new M([[5,6]]),s=new S([2,2]);gc();
         print(M===globalThis.Map,S===globalThis.Set,M===m.constructor,S===s.constructor,M===Map,S===Set);
         print(m.get(5),s.size,m instanceof Map,s instanceof Set,M instanceof Function,S instanceof Function);
         print(new M(...[[[3,4]]]).get(3),new Set(...[[1,1,2]]).size,new S('aba').size);
         for(let C of [M,S])try{C([])}catch(e){print(e.name,e.message)}",
        "true true true true true true\n6 1 true true true true\n4 2 2\nTypeError calling Map constructor without new is invalid\nTypeError calling Set constructor without new is invalid",
    ),
    (
        "function* pairs(){yield [2,'a'];yield [1,'b'];yield [2,'c']}
         let M=Map,S=Set;let m=new M(pairs()),s=new S(m.keys());fullGC();
         print([...m.keys()].join(),[...m.values()].join(),[...s].join(),new M(m).get(2));
         let a=new S([NaN,NaN,0,-0]);print(a.size,a.has(NaN),a.has(0))",
        "2,1 c,b 2,1 c\n2 true true",
    ),
    (
        "let M=Map,S=Set;Map=class R{};globalThis.Set=function(){};gc();
         let m=new M([[1,3]]),s=new S([7]);print(m instanceof M,m instanceof Map,s instanceof S,s instanceof Set);
         print(Map===globalThis.Map,Set===globalThis.Set,M.prototype===Object.getPrototypeOf(m));
         Map=M;Set=S;let r=new Map((Map=class X{},[[3,4]]));print(r instanceof M,r.get(3),new Set(s).has(7))",
        "true false true false\ntrue true true\ntrue 4 true",
    ),
    (
        "let g=createGlobalObject();let M=g.Map,S=g.Set;let m=new M([[1,2]]),s=new S([3,3]);gc();
         print(m.get(1),s.size,m instanceof M,m instanceof Map,s instanceof Set,s instanceof S);
         print(M!==Map,S!==Set,Object.getPrototypeOf(m)===g.Map.prototype,m.constructor===M,M instanceof g.Function);
         print(new Map(m).get(1),new Set(s).has(3))",
        "2 1 true false false true\ntrue true true true true\n2 true",
    ),
    (
        "let M=Map,S=Set;let seen;Object.defineProperty(S.prototype,'add',{get(){print('adder');seen=this;return function(x){gc();print('value',x,this===seen)}}});
         let xs={get [Symbol.iterator](){print('iterator');return function(){return [3,4].values()}}};
         print(new S(xs)===seen,new S(null).size);M.prototype.set=null;try{new M(xs)}catch(e){print(e.name,e.message)}",
        "adder\niterator\nvalue 3 true\nvalue 4 true\ntrue 0\nTypeError 'set' property of a Map should be callable.",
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
fn collection_subclasses() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_collections() {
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
