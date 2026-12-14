// SPDX-License-Identifier: BSD-3-Clause
//! String.prototype locale operations. Goldens use the pinned JSCOnly shell.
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
fn case_conversion_checks_every_locale_after_receiver_coercion() {
    compare(
        r#"
let log = [];
let upper=String.prototype.toLocaleUpperCase, lower=String.prototype.toLocaleLowerCase;
print(upper.name, upper.length, typeof upper.prototype, lower.length);
print(upper.call({toString(){log.push("this");return "ßix";}}, {get length(){ log.push("length"); return 2;},get 0(){log.push(0);return "en";},get 1(){log.push(1);return "tr";}}),log.join());
print("ΟΣ".toLocaleLowerCase(), "\uD800".toLocaleUpperCase().charCodeAt(0));
for(let bad of [null, ["en","_"],["fr",3]]){try{upper.call("",bad)}catch(e){print(e.name)}}
try{upper.call(null,["_"])}catch(e){print(e.name)}
try{upper.call({toString(){throw "first"}},["_"])}catch(e){print(e)}
"#,
        "toLocaleUpperCase 0 undefined 0\nSSIX this,length,0,1\nος 55296\nTypeError\nRangeError\nTypeError\nTypeError\nfirst\n",
    );
}

#[cfg(feature = "system-icu")]
#[test]
fn locale_mappings_include_expansions_context_and_nul() {
    compare(
        r#"
print("iı".toLocaleUpperCase("tr-TR-u-co-search"),"Iİ".toLocaleLowerCase("az"));
print("άι".toLocaleUpperCase("el"),"I\u0301".toLocaleLowerCase("lt"));
print("ßi\0".toLocaleUpperCase(["tr","en"]).length);
"#,
        "İI ıi\nΑΪ i̇́\n4\n",
    );
}

#[cfg(feature = "system-icu")]
#[test]
fn compare_converts_strings_before_locales_and_options() {
    compare(
        r#"
let cmp = String.prototype.localeCompare;
let trace = [];
print(cmp.name, cmp.length, typeof cmp.prototype);
print(cmp.call({toString(){trace.push('a');return '2'}}, {toString(){trace.push('b');return '10'}}, {get length(){ trace.push('l');return 0;}}, {get numeric(){trace.push('n');return true}}), trace.join());
print("ä".localeCompare("z","de"),"ä".localeCompare("z","sv"));
print("ab".localeCompare("AB","en",{sensitivity:"base"}));
try { cmp.call(null,"x",["_"]) } catch(e) {print(e.name)}
try { "x".localeCompare("x",["_"]) } catch(e) {print(e.name)}
"#,
        "localeCompare 1 undefined\n-1 a,b,l,n\n-1 1\n0\nTypeError\nRangeError\n",
    );
}

#[test]
fn object_locale_string_observes_hooks_and_returns_the_call_result() {
    compare(
        r#"
let m=Object.prototype.toLocaleString, d=Object.getOwnPropertyDescriptor(Object.prototype,'toLocaleString');
print(m.name,m.length,d.writable,d.enumerable,d.configurable,typeof m.prototype);
let count=0, value={}, receiver={get toString(){ count++;return function(){print(this===receiver,arguments.length);return value}}};
print(m.call(receiver,'en',{})===value,count);
for(let obj of [null,undefined,{toString:1},Object.create(null)])try{m.call(obj)}catch(e){print(e.name)}
let abrupt={get toString(){throw value}};
try{m.call(abrupt)}catch(e){print(e===value)}
print('abc'.toLocaleString(),[12,"x"].toLocaleString());
String.prototype.toString=function(){return "user"};
print(["x"].toLocaleString());
Object.prototype.toLocaleString=function(){return "replacement"};
print(["x"].toLocaleString());
"#,
        "toLocaleString 0 true false true undefined\ntrue 0\ntrue 1\nTypeError\nTypeError\nTypeError\nTypeError\ntrue\nabc 12,x\nuser\nreplacement\n",
    );
}

#[test]
fn array_to_string_noncallable_join_uses_the_intrinsic_and_live_tags() {
    compare(
        r#"
delete Object.prototype.toString;
let tag = Array.prototype.toString;
print(tag.call(new Proxy(()=>{},{})),tag.call(new Set),tag.call(new Map));
delete Set.prototype[Symbol.toStringTag];
Object.defineProperty(Map.prototype,Symbol.toStringTag,{value:3});
print(tag.call(new Set),tag.call(new Map));
"#,
        "[object Function] [object Set] [object Map]\n[object Object] [object Object]\n",
    );
}
