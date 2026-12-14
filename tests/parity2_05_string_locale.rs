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
