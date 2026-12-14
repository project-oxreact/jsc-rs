// SPDX-License-Identifier: BSD-3-Clause
use std::process::Command;

fn paired(script: &str) {
    let run = |exe: &std::ffi::OsStr| {
        let out = Command::new(exe)
            .args(["-e", script])
            .env("TZ", "UTC")
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let got = run(env!("CARGO_BIN_EXE_jsc").as_ref());
    if let Some(shell) = std::env::var_os("NATIVE_JSC") {
        assert_eq!(got, run(&shell));
    }
    assert!(!got.is_empty());
}

#[test]
fn now_uses_host_clock_and_genuine_zone_slots() {
    paired(
        r#"
    let n=Temporal.Now, a=Date.now(), t=n.instant(), b=Date.now();
    if(t.epochMilliseconds<a || t.epochMilliseconds>b || t===n.instant())throw "bad instant";
    let z=new Temporal.ZonedDateTime(0n,"+05:45");
    Object.defineProperty(z,"timeZoneId",{get(){throw 1}});
    gc();
    print(n.zonedDateTimeISO(z).timeZoneId, n.timeZoneId(),Object.prototype.toString.call(n));
    for(let v of [null, {}, "bad", "+25:00"]){
        try {n.plainTimeISO(v);throw "accepted"}catch(e){if(!e.name)throw e;print(e.name)}
    }"#,
    );
}

#[test]
fn calendar_year_starts_and_aliases() {
    paired(include_str!("../evidence/07/calendars/years.js"));
}

#[test]
fn calendar_month_arithmetic_and_reference_dates() {
    paired(include_str!("../evidence/07/calendars/months.js"));
}

#[cfg(feature = "system-icu")]
#[test]
fn temporal_locale_projection_and_conflicts() {
    paired(include_str!("../evidence/07/calendars/locale.js"));
}

#[cfg(feature = "system-icu")]
#[test]
fn zoned_calendar_arithmetic_and_offset_preference() {
    paired(include_str!("../evidence/07/calendars/zones.js"));
}

#[cfg(feature = "system-icu")]
#[test]
fn pre_epoch_and_extreme_calendar_projections() {
    paired(include_str!("../evidence/07/calendars/cross.js"));
}
