// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::{RuntimeValue, compile};
use std::process::Command;

const CASES: &str = r#"
function bump(o,key){return ++o[key];}
let i=0, x='name', a={x, ['k'+i]:3, 4:9, y:{v:'foo'}};
a.self=a;
print(a.x,a[4],a.y.v,a.self===a,a===a.y,bump(a,'k0'));
let b=[a,,undefined,1];
print(b.length,1 in b, 2 in b, b[0]===a, delete b[0], b.length, 0 in b);
b[9]=7; print(b.length,b[9]++,b[9]); b.length=3; print(b[9],b.length);
a['k'+i++]+=2; print(i,a.k0); a.x??=9; a.q||=5; print(a.x,a.q);
print('𐐀'.length,'xyz'[1],'abc'[9],typeof a,typeof b);
"#;

#[test]
fn object_and_array_reference_semantics() {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", CASES])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        std::str::from_utf8(&out.stdout).unwrap(),
        "name 9 foo true false 4\n4 false true true true 4 false\n10 7 8\nundefined 3\n1 6\nname 5\n2 y undefined object object\n"
    );
}

#[test]
fn cyclic_results_outlive_the_call_stack() {
    let code = "let a={};a.a=a;a.s='kept'; for(let i=0;i<5000;++i){let b={s:'discard'};b.b=b} a";
    let script = compile(&code.encode_utf16().collect::<Vec<_>>()).unwrap();
    let out = script.execute_value(500000).unwrap();
    drop(script);
    let RuntimeValue::Object(ref object) = out else {
        panic!()
    };
    assert_eq!(out, object.get(&[97]).unwrap());
    assert_eq!(object.get(&[115]).unwrap().to_string(), "kept");
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn compare_properties() {
    let script = format!("{CASES}\n{INHERITANCE}");
    let compare = |bin: std::ffi::OsString| {
        let out = Command::new(bin).args(["-e", &script]).output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        out.stdout
    };
    assert_eq!(
        compare(env!("CARGO_BIN_EXE_jsc").into()),
        compare(std::env::var_os("NATIVE_JSC").unwrap())
    );
}

#[test]
fn inherited_properties_and_primitive_receivers() {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", INHERITANCE])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        out.stdout,
        b"1 true\n3\n3 4 true 3\nundefined true false\nTypeError\nTypeError\nTypeError\n"
    );
}

const INHERITANCE: &str = r#"
    let p={x:1},o={}; o.__proto__=p;
    print(o.x,'x' in o); p.x=3; print(o.x); o.x=4;
    print(p.x,o.x,delete o.x,o.x);
    let flag=true; flag.x=1; print(flag.x,delete flag[flag],delete 's'[0]);
    function strictWrite(x){'use strict'; x.a=1}
    try {strictWrite(0)}catch(e){print(e.name)}
    try {delete null.a}catch(e){print(e.name)}
    try {'x' in 4}catch(e){print(e.name)}
    "#;
