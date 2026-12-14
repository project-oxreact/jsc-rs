// SPDX-License-Identifier: BSD-3-Clause
//! ArraySetLength and descriptor ordering. Goldens use the pinned JSCOnly shell.
use std::process::Command;

fn compare(program: &str, expected: &str) {
    let mut shells = vec![std::ffi::OsString::from(env!("CARGO_BIN_EXE_jsc"))];
    shells.extend(std::env::var_os("NATIVE_JSC"));
    for shell in shells {
        let run = Command::new(&shell).args(["-e", program]).output().unwrap();
        assert!(
            run.status.success() && run.stderr.is_empty(),
            "{shell:?}: {run:?}"
        );
        assert_eq!(String::from_utf8(run.stdout).unwrap(), expected);
    }
}

#[test]
fn length_converts_twice_and_commits_in_order() {
    compare(
        r#"
for(let mode of [0,1,2]) {
 for (let v of ["0xB", null, true, undefined, -1, 2.1, 1n, Symbol()]) {
  let a = [];
  try {
   if(mode==0) Object.defineProperty(a,"length",{value:v});
   if(mode==1) Reflect.defineProperty(a,"length",{value:v});
   if(mode==2) Object.defineProperties(a,{length:{value:v}});
   print(mode,a.length);
  } catch(e) { print(mode,e.name); }
 }
}
for(let mode of [0,1,2]){
 let events=[], a=[0,1,2];
 let d={get value(){events.push("read");return {valueOf(){ events.push(a.length);a.push(42);return 1;}}}};
 if(mode===0) Object.defineProperty(a,"length",d);
 if(mode===1) Reflect.defineProperty(a,"length",d);
 if(mode===2) Object.defineProperties(a,{length:d, get tag(){events.push("tag");return {value:99}}});
 print(events.join(),a.length,a.tag);
}
for(let v of [[1,2],[2.5,2],[4294967297,1]]){
 let i=0,a=[];
 try { Object.defineProperty(a,"length",{value:{valueOf(){return v[i++]}}});print(i,a.length); }catch(e){print(i,e.name)}
}
let a=[], calls=0, bad={valueOf(){calls++;throw "called"}};
try { Object.defineProperty(a,"length",{value:bad,get:undefined}) } catch(e){print(e.name,calls)}
try { Object.defineProperties(a,{before:{value:1},length:{value:bad},after:{value:2}}) }catch(e){print(e,calls,a.before,a.after)}
"#,
        "0 11
0 0
0 1
0 RangeError
0 RangeError
0 RangeError
0 TypeError
0 TypeError
1 11
1 0
1 1
1 RangeError
1 RangeError
1 RangeError
1 TypeError
1 TypeError
2 11
2 0
2 1
2 RangeError
2 RangeError
2 RangeError
2 TypeError
2 TypeError
read,3,4 1 undefined
read,3,4 1 undefined
read,tag,3,4 1 99
2 RangeError
2 2
2 1
TypeError 0
called 1 1 undefined
",
    );
}

#[test]
fn descriptor_values_survive_record_allocation() {
    compare(
        r#"
for(let i=0; i<300; ++i) {
    let a = [];
    try { Object.defineProperties(a, {length: {value: "-42"}}); throw "expected RangeError" }
    catch (e) { if (!(e instanceof RangeError) || a.length !== 0) throw e }
    let obj = Object.defineProperties({}, {str: {value: "x"+i}, big: {value: 123n}});
    if (obj.str !== "x"+i || obj.big !== 123n) throw "wrong descriptor";
}
print("ok");
"#,
        "ok\n",
    );
}
