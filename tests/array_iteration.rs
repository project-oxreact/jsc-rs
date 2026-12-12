// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{compiler::compile, interpreter::Error};
use std::process::Command;

const CASES: &str = r#"
print(this===globalThis, (function(){return this===globalThis})(),
    (function(){'use strict';return this===undefined})(), (()=>this)()===this);
let ctx={scale:4};
print([1,2].map(function(x){return this.scale*x},ctx).join(','));
print([1].map(function(){'use strict';return this},42)[0]);
let readers=[1].map(function(){return ()=>this.scale},ctx);
let read=readers[0];
ctx.scale=7;
print(read(),[1].map(()=>this===globalThis,ctx)[0]);
print([1].map(function(){return this===globalThis},null)[0]);
let a=[1,,3,4], seen='';
function change(x,i,src) {
    seen+=i;
    if(i===0){src[1]=8;delete src[2];src.push(10);}
    return x+i;
}
let b=a.map(change);
print(b.length, b.join('|'), 2 in b, seen);
print(a.filter(x=>x%2===0).join(','),a.filter(x=>false).length);
let visits=0;
print(a.some(n=>{visits++;return n>4}),visits,
    a.every(n=>{visits++;return n<8}),visits);
print([,].some(x=>true), [].every(x=>false),[].find(n=>true));
let sparse=[,1,,2,];
print(sparse.findIndex(x=>x===undefined),sparse.findLastIndex(x=>x===undefined),
    sparse.find(x=>x),sparse.findLast(x=>x),sparse.findIndex(x=>false));
let logs='';
print(sparse.forEach((x,i,o)=>{logs+=i+':'+x+':'+(o===sparse)+';'}),logs);
print(sparse.reduce((x,y)=>x-y),sparse.reduceRight((x,y)=>x-y),
    sparse.reduce((x,y,i)=>x+i,10));
print([,,].reduce((x,y)=>x+y,undefined));
try{[,,].reduceRight((x,y)=>x+y)}catch(e){print(e.name,e.message)}
try{[].map(1)}catch(e){print(e.name,e.message)}
let count=0;
try{null.filter(count++)}catch(e){print(e.name,count)}
try{[2,3].map(x=>{if(x===3)throw 77;return x})}catch(e){print(e)}
let saved=[10,20].map(x=>()=>++x);
let get=saved[0], other=saved[1];
print(get(),get(),other());
let base=[1,,3];Array.prototype[1]=5;
let mapped=base.map(x=>x*2);
delete Array.prototype[1];
print(mapped.join(','));
let source=[1];
print(source.map((source.push(2),x=>x*3)).join(','));
let replace=[3];
print(replace.map((replace.map=2,x=>x+4)).join(','));
"#;

#[test]
fn callback_iteration() {
    let code = compile(&CASES.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut lines = Vec::new();
    code.execute_value_with_output(50_000, |args| {
        lines.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    })
    .unwrap();
    assert_eq!(
        lines,
        [
            "true true true true",
            "4,8",
            "42",
            "7 true",
            "true",
            "4 1|9||7 false 013",
            "8,4,10 0",
            "true 2 false 4",
            "false true undefined",
            "0 2 1 2 -1",
            "undefined 1:1:true;3:2:true;",
            "-1 1 14",
            "undefined",
            "TypeError reduceRight of empty array with no initial value",
            "TypeError Array.prototype.map callback must be a function",
            "TypeError 0",
            "77",
            "11 12 21",
            "2,10,6",
            "3,6",
            "7"
        ]
    );
}

#[test]
fn skips_still_consume_instructions() {
    let s = "new Array(1000000).forEach(()=>1)";
    let code = compile(&s.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        code.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_array_iteration() {
    let mut outputs = Vec::new();
    for shell in [
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC"),
        env!("CARGO_BIN_EXE_jsc").into(),
    ] {
        let output = Command::new("timeout")
            .arg("15s")
            .arg(shell)
            .args(["-e", CASES])
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        outputs.push(output.stdout);
    }
    assert_eq!(outputs[0], outputs[1]);
}

#[test]
fn a_shadowed_intrinsic_cannot_run_the_builtin() {
    for source in [
        "let a=[1]; a.map=42; a.map(n=>n)",
        "Array.prototype.filter=0; [].filter(()=>true)",
    ] {
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(matches!(
            code.execute_value(100),
            Err(Error::Unsupported {
                opcode: "op_call",
                ..
            })
        ));
    }
}
