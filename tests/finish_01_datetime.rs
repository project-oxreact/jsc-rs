// SPDX-License-Identifier: BSD-3-Clause
//! First `Intl.DateTimeFormat` slice: Gregorian rendering, resolved options,
//! branding, time zone handling and collection. The native differential test
//! replays every script against the pinned shell.

use std::process::{Command, Output};

fn run(binary: &str, source: &str) -> Output {
    Command::new(binary)
        .args(["-e", source])
        .env("TZ", "UTC")
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .output()
        .expect("run shell")
}

fn shell(source: &str) -> String {
    let output = run(env!("CARGO_BIN_EXE_jsc"), source);
    assert!(
        output.status.success(),
        "{:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

const FORMATS: &str = r#"
let d = new Date(0);
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC'}).format(d));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', year:'numeric', month:'long', day:'numeric', weekday:'long'}).format(d));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', month:'short', day:'2-digit', year:'numeric'}).format(new Date(Date.UTC(2020,1,3,4,5,6))));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', year:'numeric', month:'2-digit', day:'2-digit'}).format(new Date(Date.UTC(2020,1,3))));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', year:'numeric', month:'numeric', day:'numeric'}).format(new Date(-86400000)));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', year:'numeric', month:'numeric', day:'numeric'}).format(new Date(Date.UTC(2020,1,29))));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', hour:'numeric', minute:'numeric', second:'numeric'}).format(d));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', hour:'2-digit', minute:'2-digit', hour12:false}).format(d));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', hour:'numeric', minute:'numeric', hourCycle:'h23'}).format(d));
print(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', weekday:'short', year:'numeric', month:'short', day:'numeric', hour:'numeric', minute:'2-digit'}).format(new Date(Date.UTC(2024,11,31,23,59))));
"#;

const RESOLVED: &str = r#"
let show = o => print(JSON.stringify(o));
show(new Intl.DateTimeFormat('en-US', {timeZone:'UTC'}).resolvedOptions());
show(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', year:'numeric', month:'long', day:'numeric', weekday:'long'}).resolvedOptions());
show(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', hour:'numeric', minute:'numeric', second:'numeric'}).resolvedOptions());
show(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', hour:'2-digit', minute:'2-digit', hour12:false}).resolvedOptions());
show(new Intl.DateTimeFormat('en-US', {timeZone:'UTC', hour:'numeric', hour12:true, hourCycle:'h23'}).resolvedOptions());
show(new Intl.DateTimeFormat('en-US', {calendar:'gregory', numberingSystem:'latn', timeZone:'UTC', month:'narrow', day:'numeric'}).resolvedOptions());
print(Intl.DateTimeFormat.length, Intl.DateTimeFormat.name);
print(JSON.stringify(Intl.DateTimeFormat.supportedLocalesOf(['en-US'])));
"#;

const BRANDING: &str = r#"
let f = new Intl.DateTimeFormat('en-US', {timeZone:'UTC', year:'numeric', month:'numeric', day:'numeric'});
print(typeof f.format, f.format.length, f.format.name === '');
let g = f.format;
print(g(new Date(0)), g === f.format);
for (let call of [() => Intl.DateTimeFormat.prototype.format.call({}), () => Intl.DateTimeFormat.prototype.resolvedOptions.call(1)]) {
  try { call(); print('no throw'); } catch (e) { print(e.name); }
}
try { new Intl.DateTimeFormat('en-US', {timeZone:'Nowhere/Zone'}); print('no throw'); } catch (e) { print(e.name); }
try { new Intl.DateTimeFormat('en-US', {hourCycle:'h25'}); print('no throw'); } catch (e) { print(e.name); }
try { new Intl.DateTimeFormat('en-US', {timeZone:'UTC'}).format(undefined); print('undefined ok'); } catch (e) { print(e.name); }
try { new Intl.DateTimeFormat('en-US', {timeZone:'UTC'}).format(NaN); print('no throw'); } catch (e) { print(e.name); }
"#;

const COLLECTION: &str = r#"
function make() { return new Intl.DateTimeFormat('en-US', {timeZone:'UTC', year:'numeric', month:'long', day:'numeric', hour:'numeric', minute:'2-digit'}); }
let f = make(), format = f.format;
let before = format(new Date(Date.UTC(1999,11,31,23,59)));
fullGC();
let middle = f.format(new Date(Date.UTC(2000,0,1,0,0)));
fullGC();
let after = format(new Date(Date.UTC(2000,0,1)));
print(before); print(middle); print(after);
print(f.format === format, typeof f.format, f.resolvedOptions().timeZone);
"#;

const ZONES: &str = r#"
for (let id of ["utc", "GMT", "Etc/UTC", "+01", "+2359", "-00:00", "-00:45", "Etc/GMT+5", "Etc/GMT-14", "Etc/GMT+13", "Etc/GMTfoo", "+24", "-01:60"]) {
    try {
        let f = new Intl.DateTimeFormat("en-US", {timeZone:id});
        print(f.resolvedOptions().timeZone, f.format(0));
    } catch(e) { print(e.name) }
}
"#;

#[test]
fn fixed_offsets_and_invalid_zone_ids() {
    assert_eq!(
        shell(ZONES),
        "UTC 1/1/1970\nGMT 1/1/1970\nEtc/UTC 1/1/1970\n+01:00 1/1/1970\n+23:59 1/1/1970\n+00:00 1/1/1970\n-00:45 12/31/1969\nEtc/GMT+5 12/31/1969\nEtc/GMT-14 1/1/1970\nRangeError\nRangeError\nRangeError\nRangeError\n"
    );
}

fn all() -> [(&'static str, &'static str); 5] {
    [
        ("formats", FORMATS),
        ("zones", ZONES),
        ("resolved", RESOLVED),
        ("branding", BRANDING),
        ("collection", COLLECTION),
    ]
}

#[test]
fn formats_calendar_fields_in_en_us() {
    assert_eq!(
        shell(FORMATS),
        "1/1/1970\n\
         Thursday, January 1, 1970\n\
         Feb 03, 2020\n\
         02/03/2020\n\
         12/31/1969\n\
         2/29/2020\n\
         12:00:00 AM\n\
         00:00\n\
         00:00\n\
         Tue, Dec 31, 2024, 11:59 PM\n"
    );
}

#[test]
fn resolved_options_keep_native_field_order() {
    assert_eq!(
        shell(RESOLVED),
        "{\"locale\":\"en-US\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"year\":\"numeric\",\"month\":\"numeric\",\"day\":\"numeric\"}\n\
         {\"locale\":\"en-US\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"weekday\":\"long\",\"year\":\"numeric\",\"month\":\"long\",\"day\":\"numeric\"}\n\
         {\"locale\":\"en-US\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"hourCycle\":\"h12\",\"hour12\":true,\"hour\":\"numeric\",\"minute\":\"2-digit\",\"second\":\"2-digit\"}\n\
         {\"locale\":\"en-US\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"hourCycle\":\"h23\",\"hour12\":false,\"hour\":\"2-digit\",\"minute\":\"2-digit\"}\n\
         {\"locale\":\"en-US\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"hourCycle\":\"h12\",\"hour12\":true,\"hour\":\"numeric\"}\n\
         {\"locale\":\"en-US\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"month\":\"narrow\",\"day\":\"numeric\"}\n\
         0 DateTimeFormat\n\
         [\"en-US\"]\n"
    );
}

#[test]
fn branding_and_bound_format_are_enforced() {
    assert_eq!(
        shell(BRANDING),
        "function 1 true\n\
         1/1/1970 true\n\
         TypeError\n\
         TypeError\n\
         RangeError\n\
         RangeError\n\
         undefined ok\n\
         RangeError\n"
    );
}

#[test]
fn formatter_and_bound_function_survive_collection() {
    assert_eq!(
        shell(COLLECTION),
        "December 31, 1999 at 11:59 PM\n\
         January 1, 2000 at 12:00 AM\n\
         January 1, 2000 at 12:00 AM\n\
         true function UTC\n"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC pointing at the bounded pinned reference shell"]
fn native_matches_datetime_slice() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    let native = native.to_string_lossy();
    for (name, source) in all() {
        let reference = run(&native, source);
        let candidate = run(env!("CARGO_BIN_EXE_jsc"), source);
        assert_eq!(
            reference.status.code(),
            candidate.status.code(),
            "{name}: status"
        );
        assert_eq!(reference.stdout, candidate.stdout, "{name}: stdout");
        assert_eq!(reference.stderr, candidate.stderr, "{name}: stderr");
    }
}
