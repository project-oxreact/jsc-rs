// SPDX-License-Identifier: BSD-3-Clause
use std::process::Command;

fn compare(source: &str, expected: &str) {
    let run = |path: &str| {
        let output = Command::new(path)
            .env("TZ", "UTC")
            .env("LC_ALL", "C.UTF-8")
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{path}: {output:?}"
        );
        String::from_utf8(output.stdout).unwrap()
    };
    if let Ok(native) = std::env::var("NATIVE_JSC") {
        assert_eq!(run(&native), expected, "native");
    }
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc")), expected);
}

#[test]
fn observable_order_and_errors() {
    compare(
        r#"
let keys=[];
let f=Intl.DateTimeFormat("en-US",new Proxy({},{get(t,k){keys.push(k)}}));
print(keys.join(","));
print(f.format({valueOf(){print("valueOf");return 0}}));
for(let options of [
 {calendar:"x",get numberingSystem(){throw "late"}},
 {numberingSystem:"1",get hour12(){throw "late"}},
 {hourCycle:"h13",get timeZone(){throw "late"}},
 {timeZone:"PST",get weekday(){throw "late"}},
 {era:"foo",get year(){throw "late"}},
 {dayPeriod:"wide",get hour(){throw "late"}},
 {fractionalSecondDigits:{valueOf(){print("digits");return 0}},get timeZoneName(){throw "late"}},
 {timeZoneName:"medium",get formatMatcher(){throw "late"}},
 {formatMatcher:"bad",get dateStyle(){throw "late"}},
 {dateStyle:"full",day:"numeric"},
 {get timeStyle(){throw "sentinel"}}
])try{new Intl.DateTimeFormat("en",options); print("miss")}catch(e){print(e.name||e)}
"#,
        "localeMatcher,calendar,numberingSystem,hour12,hourCycle,timeZone,weekday,era,year,month,day,dayPeriod,hour,minute,second,fractionalSecondDigits,timeZoneName,formatMatcher,dateStyle,timeStyle\nvalueOf\n1/1/1970\nRangeError\nRangeError\nRangeError\nRangeError\nRangeError\nRangeError\ndigits\nRangeError\nRangeError\nRangeError\nTypeError\nsentinel\n",
    );
}

#[test]
fn localized_patterns_parts_and_options() {
    compare(
        include_str!("parity2_06_datetime/common.js"),
        include_str!("parity2_06_datetime/common.txt"),
    );
}

#[test]
fn intervals_and_abrupt_conversions() {
    compare(
        include_str!("parity2_06_datetime/range.js"),
        include_str!("parity2_06_datetime/range.txt"),
    );
}

#[test]
fn locale_info_and_supported_values() {
    compare(
        include_str!("parity2_06_datetime/locale.js"),
        include_str!("parity2_06_datetime/locale.txt"),
    );
}

#[test]
fn temporal_slots_and_warm_reads() {
    compare(
        include_str!("parity2_06_datetime/temporal.js"),
        include_str!("parity2_06_datetime/temporal.txt"),
    );
}

#[test]
#[cfg(feature = "system-icu")]
fn pre_epoch_calendar_eras() {
    compare(
        r#"for(let calendar of ["coptic","islamic-tbla"]) {
        let d=new Date(0);d.setFullYear(250,5,15);
        let f=new Intl.DateTimeFormat("en",{calendar,year:"numeric",era:"long"});
        print(f.format(d),f.formatToParts(d).find(p=>p.type==="era").value);
    }"#,
        include_str!("parity2_06_datetime/era.txt"),
    );
}

#[test]
fn fallback_numbering_systems_and_fractional_separator() {
    compare(
        include_str!("parity2_06_datetime/fallback.js"),
        include_str!("parity2_06_datetime/fallback.txt"),
    );
}

#[test]
fn named_zones_before_and_after_transitions() {
    compare(
        include_str!("parity2_06_datetime/transitions.js"),
        include_str!("parity2_06_datetime/transitions.txt"),
    );
}

#[test]
#[cfg(feature = "system-icu")]
fn implicit_and_explicit_calendar_data_locales() {
    compare(
        include_str!("parity2_06_datetime/calendars.js"),
        include_str!("parity2_06_datetime/calendars.txt"),
    );
}

#[test]
fn temporal_brands_and_calendar_projection() {
    compare(
        include_str!("parity2_06_datetime/brands.js"),
        include_str!("parity2_06_datetime/brands.txt"),
    );
}

#[test]
fn option_read_order_including_supported_locales() {
    compare(
        include_str!("parity2_06_datetime/effects.js"),
        include_str!("parity2_06_datetime/effects.txt"),
    );
}

#[test]
fn legacy_unwrap_is_limited_to_format_and_resolved_options() {
    compare(
        include_str!("parity2_06_datetime/legacy.js"),
        include_str!("parity2_06_datetime/legacy.txt"),
    );
}

#[test]
fn locale_fields_script_region_and_keyword_fallbacks() {
    compare(
        include_str!("parity2_06_datetime/locale_fields.js"),
        include_str!("parity2_06_datetime/locale_fields.txt"),
    );
}

#[test]
fn localized_interval_fields_sources_and_folds() {
    compare(
        include_str!("parity2_06_datetime/interval_fields.js"),
        include_str!("parity2_06_datetime/interval_fields.txt"),
    );
}

#[test]
fn default_fields_for_date_methods_and_formatter() {
    compare(
        include_str!("parity2_06_datetime/selection.js"),
        include_str!("parity2_06_datetime/selection.txt"),
    );
}

#[test]
#[cfg(feature = "system-icu")]
fn calendar_parts_across_lunar_new_year() {
    compare(
        include_str!("parity2_06_datetime/calendar_parts.js"),
        include_str!("parity2_06_datetime/calendar_parts.txt"),
    );
}
