// SPDX-License-Identifier: BSD-3-Clause
use std::{env, process::Command};

fn compare(js: &str, expected: &str) {
    for exe in [
        Some(env!("CARGO_BIN_EXE_jsc").into()),
        env::var_os("NATIVE_JSC"),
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
fn branded_era_fields_and_calendar_identity() {
    compare(
        r#"
        let D=Temporal.PlainDate, d=new D(0,2,29,"GrEgOrY");
        let y=d.toPlainYearMonth(), m=d.toPlainMonthDay();
        gc();
        print(d.calendarId,d.year,d.era,d.eraYear,d.dayOfYear,d.weekOfYear,d.yearOfWeek);
        print(d.toJSON(),y.toJSON(),m.toJSON(),y.era,y.eraYear);
        print(y.toPlainDate({day:29}).toJSON(),m.toPlainDate({era:"bc",eraYear:1}).toJSON());
        print(y.add("P1Y").toJSON(),m.with({year:2023}).toJSON(),d.add("P1D").toJSON());
        print(y.equals("0000-02"),y.equals("0000-02-17[u-ca=gregory]"));
        let iso=d.withCalendar("iso8601");
        Object.defineProperty(m,"calendar",{get(){throw "observed"}});
        print(d.equals(iso),D.compare(d,iso),iso.withCalendar(m).equals(d),iso.era);
        print(D.from("0000-02-29[!u-ca=gregory]").toString({calendarName:"never"}));
        print(new Temporal.PlainYearMonth(2024,2,"gregory",29).toString({calendarName:"critical"}));
        for(let f of [()=>y.until("0000-02"),()=>m.with({month:2}),()=>Temporal.PlainYearMonth.from("2000-01[u-ca=gregory]"),()=>new D(1,1,1,"gregorian")])
            try{f()}catch(e){print(e.name)}
    "#,
        "gregory 0 bce 1 60 undefined undefined\n0000-02-29[u-ca=gregory] 0000-02-01[u-ca=gregory] 1972-02-29[u-ca=gregory] bce 1\n0000-02-29[u-ca=gregory] 0000-02-29[u-ca=gregory]\n0001-02-01[u-ca=gregory] 1972-02-28[u-ca=gregory] 0000-03-01[u-ca=gregory]\nfalse true\nfalse 0 true undefined\n0000-02-29\n2024-02-29[!u-ca=gregory]\nRangeError\nTypeError\nRangeError\nRangeError",
    );
}

#[test]
fn observable_era_conversion_and_error_order() {
    compare(
        r#"
        let D=Temporal.PlainDate, log=[];
        const bag=new Proxy({calendar:"gregory",day:28,month:2,
            era:{toString(){log.push("string");return "BC"}},
            eraYear:{valueOf(){log.push("number");return 2}}},{get(t,k){log.push(k);return t[k]}});
        let d=D.from(bag,{get overflow(){log.push("overflow");return "reject"}});
        print(d.toJSON(),log.join(","));
        print(d.with({era:"ad",eraYear:2020}).toJSON());
        let v={calendar:"gregory",month:2,day:1};
        for(let fields of [{era:"ce"},{era:"bogus",eraYear:2},{era:"ce",eraYear:3,year:4},{monthCode:"M03"}])
            try{D.from({...v,...fields})}catch(e){print(e.name)}
        try{D.from({...v,get era(){throw "stop"},get month(){print("bad")}})}catch(e){print(e)}
        print(D.from({year:2020,month:1,day:1,get era(){throw "unexpected"}}).toJSON());
    "#,
        "-000001-02-28[u-ca=gregory] calendar,day,era,string,eraYear,number,month,monthCode,year,overflow\n2020-02-28[u-ca=gregory]\nTypeError\nRangeError\nRangeError\nTypeError\nstop\n2020-01-01",
    );
}

#[test]
fn month_day_checks_calendar_inputs_before_using_the_reference_year() {
    compare(
        r#"
        for (const arg of [
            "+999999-01-01", "-271821-01-01[u-ca=gregory]", "+275760-12-31[u-ca=gregory]",
            "-271821-04-19[u-ca=gregory]", "+275760-09-13[u-ca=gregory]",
            {year:999999,month:1,day:1}, {year:275760,month:12,day:1,calendar:"gregory"},
            {year:275761,monthCode:"M02",day:29,calendar:"gregory"},
            {era:"bce",eraYear:999999,monthCode:"M02",day:29,calendar:"gregory"}
        ]) {
            try { print(Temporal.PlainMonthDay.from(arg).toString()); }
            catch (e) { print(e.name); }
        }
        "#,
        "01-01\nRangeError\nRangeError\n1972-04-19[u-ca=gregory]\n1972-09-13[u-ca=gregory]\n01-01\n1972-12-01[u-ca=gregory]\nRangeError\nRangeError",
    );
}
