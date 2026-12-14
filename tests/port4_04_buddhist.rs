// SPDX-License-Identifier: BSD-3-Clause
use std::{env, process::Command};

fn compare(js: &str, expected: &str) {
    for exe in [
        Some(env!("CARGO_BIN_EXE_jsc").into()),
        env::var_os("NATIVE_JSC_BIN").or_else(|| env::var_os("NATIVE_JSC")),
    ]
    .into_iter()
    .flatten()
    {
        let output = Command::new(&exe)
            .args(["-e", js])
            .env("TZ", "UTC")
            .env("LC_ALL", "C.UTF-8")
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{exe:?} {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{expected}\n"),
            "{exe:?}"
        );
    }
}

#[test]
fn buddhist_fields_and_iso_storage_round_trip_across_year_zero() {
    compare(
        r#"
        const D=Temporal.PlainDate, calendar="buddhist";
        const date=new D(2024,2,29,"BuDdHiSt");
        print(date.toJSON(),date.year,date.era,date.eraYear,date.dayOfYear,date.weekOfYear);
        const bag=D.from({calendar,year:2567,era:"BE",eraYear:2567,monthCode:"M02",day:29});
        print(date.equals(bag),D.compare(date,new D(2024,2,29)),bag.withCalendar("iso8601").year);
        print(bag.with({year:2566}).toJSON(),bag.with({era:"be",eraYear:2543}).toJSON());
        print(bag.add({years:1}).year,bag.subtract({days:1}).day,bag.daysInYear);
        for (const year of [-1,0,1,543,2125,276303]) {
            const d=D.from({calendar,year,month:2,day:29});
            print(d.toJSON(),d.era,d.eraYear,d.inLeapYear,D.from(d.toJSON()).year);
        }
        "#,
        "2024-02-29[u-ca=buddhist] 2567 be 2567 60 undefined
true 0 2024
2023-02-28[u-ca=buddhist] 2000-02-29[u-ca=buddhist]
2568 28 366
-000544-02-29[u-ca=buddhist] be -1 true -1
-000543-02-28[u-ca=buddhist] be 0 false 0
-000542-02-28[u-ca=buddhist] be 1 false 1
0000-02-29[u-ca=buddhist] be 543 true 543
1582-02-28[u-ca=buddhist] be 2125 false 2125
+275760-02-29[u-ca=buddhist] be 276303 true 276303",
    );
}

#[test]
fn buddhist_partial_dates_resolve_leap_days_before_projection() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        const calendar="buddhist", d=D.from("2024-02-29[u-ca=buddhist]");
        const y=Y.from({calendar,era:"be",eraYear:2567,month:2});
        const m=M.from({calendar,monthCode:"M02",day:29});
        print(y.toJSON(),y.year,y.era,y.eraYear,y.daysInMonth,y.inLeapYear);
        print(y.equals(d.toPlainYearMonth()),m.equals(d.toPlainMonthDay()),Y.from(d).year,M.from(d).day);
        print(y.toPlainDate({day:29}).equals(d),m.toPlainDate({era:"be",eraYear:2567}).equals(d));
        print(m.toJSON(),m.toPlainDate({year:2566}).toJSON(),m.with({year:2566}).day);
        print(y.with({month:3}).year,y.add("P1Y").year,y.until(y.add("P13M")).toString());
        print(new Y(2024,2,calendar,29).toJSON(),new M(2,29,calendar,2024).toJSON());
        print(Y.from("2024-02-29[u-ca=buddhist]").year,M.from("2024-02-29[u-ca=buddhist]").toJSON());
        "#,
        "2024-02-01[u-ca=buddhist] 2567 be 2567 29 true
true true 2567 29
true true
1972-02-29[u-ca=buddhist] 2023-02-28[u-ca=buddhist] 28
2567 2568 P1Y1M
2024-02-29[u-ca=buddhist] 2024-02-29[u-ca=buddhist]
2567 1972-02-29[u-ca=buddhist]",
    );
}

#[test]
fn era_read_order_consistency_and_range_checks() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        const calendar="buddhist", log=[];
        const bag=new Proxy({calendar,day:29,month:2,
            era:{toString(){log.push("text");return "be"}},
            eraYear:{valueOf(){log.push("number");return 2567}}},
            {get(o,k){log.push(k);return o[k]}});
        const d=D.from(bag,{get overflow(){log.push("overflow");return "reject"}});
        print(d.year,log.join(","));
        for (const f of [
            ()=>D.from({calendar,year:1e100,month:2}),
            ()=>Y.from({calendar,era:"ce",eraYear:1}),
            ()=>M.from({calendar,era:"ce",eraYear:1,month:2}),
            ()=>d.with({era:"be"}),
            ()=>d.with({eraYear:2566}),
            ()=>d.with({era:"ce",eraYear:2567}),
            ()=>d.with({year:2024,era:"be",eraYear:2567}),
            ()=>d.with({year:2566},{overflow:"reject"}),
            ()=>M.from({calendar,month:2,day:29}),
            ()=>M.from({calendar,year:276304,month:1,day:1}),
            ()=>Y.from({calendar,year:-1e100,month:1}),
            ()=>Y.from({calendar,era:"be",eraYear:1e100,month:1}),
            ()=>Y.from({calendar:"gregory",era:"be",eraYear:2567,month:1})
        ]) {try { print(f().toJSON()) } catch(e) { print(e.name) }}
        "#,
        "2567 calendar,day,era,text,eraYear,number,month,monthCode,year,overflow
TypeError
TypeError
TypeError
TypeError
TypeError
RangeError
RangeError
RangeError
TypeError
RangeError
RangeError
RangeError
RangeError",
    );
}

#[cfg(feature = "system-icu")]
#[test]
fn partial_locale_and_parts_use_the_buddhist_calendar() {
    compare(
        r#"
        const y=new Temporal.PlainYearMonth(2024,2,"buddhist");
        const m=new Temporal.PlainMonthDay(2,29,"buddhist");
        const locale="en-US-u-ca-buddhist";
        const fmt=new Intl.DateTimeFormat(locale,{timeZone:"UTC"});
        for(const value of [y,m]) {
            print(value.toLocaleString(locale),fmt.format(value));
            print(fmt.formatToParts(value).map(p=>p.type+"="+p.value).join("|"));
            try {print(value.toLocaleString("en-US"))} catch(e) {print(e.name)}
        }
        "#,
        "2/2567 BE 2/2567 BE
month=2|literal=/|year=2567|literal= |era=BE
RangeError
2/29 2/29
month=2|literal=/|day=29
RangeError",
    );
}
