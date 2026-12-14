// SPDX-License-Identifier: BSD-3-Clause
//! RelativeTimeFormat. Goldens use the pinned JSCOnly shell.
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
fn relative_time_preserves_effect_order_and_uses_rounded_number_parts() {
    compare(
        r#"
let C=Intl.RelativeTimeFormat,m=C.prototype.format;
print(C.name,C.length,m.length,C.prototype.formatToParts.length,C.supportedLocalesOf.length);
let events=[];
let fmt=new C("en-US",new Proxy({numeric:"auto"},{get(t,k){events.push(k);return t[k]}}));
print(events.join(","),JSON.stringify(fmt.resolvedOptions()));
print(fmt.format({valueOf(){events.push("number");return -1}},{toString(){events.push("unit");return "days"}}));
print(events.slice(-2).join(","));
let unit={toString(){print("unit");return "hour"}};
for (let v of [Symbol(), 1n, NaN, Infinity])try{fmt.format(v,unit)}catch(e){print(e.name)}
try{m.call({}, {valueOf(){print("oops")}},unit)}catch(e){print(e.name)}
print(JSON.stringify(fmt.formatToParts(-1000.5,"years")));
print(JSON.stringify(fmt.formatToParts(0,"days")));
class MyTime extends C {}
let f=new MyTime("pl-PL",{style:"long"});
gc();
print(f instanceof MyTime,f.format(-2,"days"),f.format(5,"day"),f.format(1.2,"days"));
print(new C("en").format(-0,"seconds"));
"#,
        r#"RelativeTimeFormat 0 2 2 1
localeMatcher,numberingSystem,style,numeric {"locale":"en-US","style":"long","numeric":"auto","numberingSystem":"latn"}
yesterday
number,unit
TypeError
TypeError
unit
RangeError
unit
RangeError
TypeError
[{"type":"integer","value":"1","unit":"year"},{"type":"group","value":",","unit":"year"},{"type":"integer","value":"000","unit":"year"},{"type":"decimal","value":".","unit":"year"},{"type":"fraction","value":"5","unit":"year"},{"type":"literal","value":" years ago"}]
[{"type":"literal","value":"today"}]
true 2 dni temu za 5 dni za 1,2 dnia
0 seconds ago
"#,
    );
}
