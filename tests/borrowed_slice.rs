// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    compiler::{Script, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "function mapped(a,b){a=7;delete arguments[1];arguments.length=4;
           let r=Array.prototype.slice.call(arguments);a=8;
           print(Array.isArray(r),r.length,r[0],1 in r,r[2],3 in r,arguments[0])}
         function strict(a){'use strict';a=7;return Array.prototype.slice.call(arguments,-2)}
         function escaped(a){let f=()=>a;return arguments}
         mapped(1,2,3);print(strict(1,2).join(),Array.prototype.slice.call(escaped(4,5),1).join())",
        "true 4 7 false 3 false 8\n1,2 5",
    ),
    (
        "function change(n){
           arguments.length=n;
           return Array.prototype.slice.call(arguments,1,3)
         }
         print(change(-1,2,3).length,change('2.9',2,3).join(),change(4294967297,2,3).join());
         let count=0;
         try{Array.prototype.slice.call(null,++count,++count,++count)}catch(e){print(e.name,count)}",
        "0 2 2,3\nTypeError 3",
    ),
    (
        "let item={},a=[0,item,,undefined,,];let r=Array.prototype.slice.call(a,1);
         let d=Object.getOwnPropertyDescriptor(r,'0');
         print(r!==a,r[0]===item,r.length,1 in r,2 in r,3 in r,d.writable,d.enumerable,d.configurable);
         let s=Array['prototype']['slice']['call']('a😀z',1,-1);
         print(Array.isArray(s),s.length,s[0].charCodeAt(0),s[1].charCodeAt(0));
         print(Array.prototype.slice.call(new Uint8Array([8,9]),1).join())",
        "true true 4 false true false true true true\ntrue 2 55357 56832\n9",
    ),
    (
        "let log='';
         let p={get length(){log+='l';return this.n},get 2(){log+='p';return this.v}};
         let o={__proto__:p,n:6,v:7,get 1(){log+='g';delete this[2];this[3]=8;this.n=0;return 5},2:6};
         Object.defineProperty(o,4,{value:undefined});
         let r=Array.prototype.slice.call(o,1);
         print(log,r.length,r.join(),Object.hasOwn(r,1),Object.hasOwn(r,3),4 in r)",
        "lgp 5 5,7,8,, true true false",
    ),
    (
        "let a=[1,,3,4];let p={get 1(){this.length=2;return this[0]+8},3:10};
         Object.setPrototypeOf(a,p);
         let r=Array.prototype.slice.call(a);
         print(a.length,r.length,r.join(),Object.hasOwn(r,1),Object.hasOwn(r,2),Object.hasOwn(r,3))",
        "2 4 1,9,,10 true false true",
    ),
    (
        "let log='';function arg(k,v){log+=k;return v}
         let o={get length(){log+='l';return {valueOf(){log+='v';return '3.8'}}},
           get 1(){log+='i';return 6},get 2(){throw 8}};
         let a={get valueOf(){log+='g';return function(){log+='a';return this}},toString(){log+='s';return '1'}};
         let b={[Symbol.toPrimitive](hint){log+=hint;return -1}};
         let r=Array.prototype.slice.call(arg('R',o),arg('S',a),arg('E',b),arg('X',0));
         print(log,r.join())",
        "RSEXlvgasnumberi 6",
    ),
    (
        "function s(o,a,b){return Array.prototype.slice.call(o,a,b)}
         let o={length:'4.8',0:1,1:2,2:3,3:4};
         print(s(o,-2.9,Infinity).join(),s(o,-Infinity,-1.1).join(),s(o,NaN,'2.5').join());
         print(s(o,1,undefined).length,s(o,1,null).length,s(o,0,{valueOf(){}}).length,s(o,4,1).length);
         print(s({length:-2}).length,s({}).length,s({length:true,0:9})[0],s(1).length);
         print(s({length:4294967297,4294967296:7},-1)[0],s({length:Infinity,9007199254740990:8},-1)[0]);
         try{s({length:4294967296})}catch(e){print(e.name,e.message)}",
        "3,4 1,2,3 1,2\n3 0 0 0\n0 0 9 0\n7 8\nRangeError Length exceeded the maximum array length",
    ),
    (
        "let log='';function fail(c){log+=c;throw c}
         let o={get length(){return fail('l')}},b={valueOf(){return fail('b')}};
         try{Array.prototype.slice.call(o,b,fail('a'))}catch(e){log+=e}
         try{Array.prototype.slice.call(o,b)}catch(e){log+=e}
         try{Array.prototype.slice.call({length:0},b,b)}catch(e){log+=e}
         let p={get 1(){return fail('i')}},x={__proto__:p,length:3,get 0(){log+='g'},get 2(){fail('x')}};
         try{Array.prototype.slice.call(x)}catch(e){log+=e}finally{log+='f'}
         print(log)",
        "aallbbgiif",
    ),
    (
        "for(let x of [null,undefined,{length:1n},{length:Symbol()}]){
           try{Array.prototype.slice.call(x)}catch(e){print(e.name,e.message)}
         }
         try{Array.prototype.slice.call([],Symbol())}catch(e){print(e.name)}
         try{Array.prototype.slice.call([],0,1n)}catch(e){print(e.name)}
         try{Array.prototype.slice.call([],{[Symbol.toPrimitive](){return {}}})}catch(e){print(e.message)}",
        "TypeError null is not an object (evaluating 'Array.prototype.slice.call(x)')\nTypeError undefined is not an object (evaluating 'Array.prototype.slice.call(x)')\nTypeError Conversion from 'BigInt' to 'number' is not allowed.\nTypeError Cannot convert a symbol to a number\nTypeError\nTypeError\nSymbol.toPrimitive returned an object",
    ),
    (
        "function shadow(Array){return Array.prototype.slice.call({v:5},2)}
         let fake={prototype:{slice(a){return this.v+a}}};print(shadow(fake));
         function replace(){Array.prototype.slice=function(a){return this.v*a};return 1}
         let r=Array.prototype.slice.call([1,2,3],replace());
         print(r.join(),Array.prototype.slice.call({v:6},3));
         Array.prototype.slice={call(v){return v+1}};print(Array.prototype.slice.call(4))",
        "7\n2,3 18\n5",
    ),
    (
        "let log='',a=[1,2];a.constructor={get [Symbol.species](){log+='s';a[0]=8;return null}};
         let r=Array.prototype.slice.call(a,{valueOf(){log+='a';return 0}});
         print(log,r.join());
         a.constructor={get [Symbol.species](){throw 42}};
         try{Array.prototype.slice.call(a,1,0)}catch(e){print(e)}
         let o={get constructor(){throw 5},length:1,0:3};
         print(Array.prototype.slice.call(o)[0])",
        "as 8,2\n42\n3",
    ),
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = Vec::new();
    script(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

#[test]
fn borrowed_slice() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn borrowed_slice_limits() {
    let sparse = script("Array.prototype.slice.call({length:1000})");
    assert!(matches!(
        sparse.execute_value(200),
        Err(Error::BudgetExceeded(_))
    ));
    let recur = script(
        "let o={length:1,get 0(){return Array.prototype.slice.call(this)}};try{Array.prototype.slice.call(o)}catch(e){e.name}",
    );
    assert_eq!(
        recur.execute_value(500_000).unwrap().to_string(),
        "RangeError"
    );
    for (source, opcode) in [
        (
            "let a=[];a.constructor={[Symbol.species]:function C(){}};Array.prototype.slice.call(a)",
            "array slice species",
        ),
        (
            "Array.prototype.slice.call([1],[0])",
            "array slice conversion",
        ),
    ] {
        assert!(
            matches!(script(source).execute_value(1000), Err(Error::Unsupported{opcode: name,..}) if name==opcode),
            "{source}"
        );
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_borrowed_slice() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let reference = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            reference.status.success() && reference.stderr.is_empty(),
            "{source}\n{reference:?}"
        );
        assert_eq!(
            output(source),
            String::from_utf8(reference.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
