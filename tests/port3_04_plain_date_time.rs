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
fn calendar_survives_construction_with_and_partial_projection() {
    compare(
        r#"
        const T = Temporal.PlainDateTime;
        const dt = T.from({calendar:"gregory",year:2024,month:2,day:29});
        print(dt.calendarId, Temporal.PlainYearMonth.from(dt).calendarId, Temporal.PlainMonthDay.from(dt).calendarId);
        const d = new T(2024,2,29,1,2,3,4,5,6,"GrEgOrY");
        print(d.calendarId,d.era,d.eraYear,d.weekOfYear,d.yearOfWeek);
        const changed=d.with({hour:8});
        print(changed.calendarId,changed.toJSON(),changed.toPlainDate().calendarId);
        const bce=changed.with({era:"bce",eraYear:1});
        print(bce.calendarId,bce.year,bce.era,bce.eraYear,bce.day);
        for (const b of [{era:"ce"},{era:"ce",eraYear:2,year:3}]) {
            try {d.with(b)} catch(e) {print(e.name)}
        }
        "#,
        "gregory gregory gregory\ngregory ce 2024 undefined undefined\ngregory 2024-02-29T08:02:03.004005006 gregory\ngregory 0 bce 1 29\nTypeError\nRangeError",
    );
}

#[test]
fn gregorian_getters_and_coercions_are_interleaved_and_iso_skips_era() {
    compare(
        r#"
        let log=[];
        const handler={get(o,k){log.push(k);return o[k]}};
        const fields={calendar:"gregory",day:29,month:2,
            era:{toString(){log.push("text");return "bce"}},
            eraYear:{valueOf(){log.push("number");return 1}}};
        const dt=Temporal.PlainDateTime.from(new Proxy(fields,handler));
        print(dt.year,log.join(","));
        log=[];
        print(dt.with(new Proxy({hour:2},handler)).calendarId,log.join(","));
        const iso=Temporal.PlainDateTime.from({year:2000,month:1,day:1,get era(){throw 1}});
        print(iso.with({day:2,get eraYear(){throw 2}}).calendarId);
        "#,
        "0 calendar,day,era,text,eraYear,number,hour,microsecond,millisecond,minute,month,monthCode,nanosecond,second,year\ngregory calendar,timeZone,day,era,eraYear,hour,microsecond,millisecond,minute,month,monthCode,nanosecond,second,year\niso8601",
    );
}

#[test]
fn branded_calendar_inputs_use_slots_and_preserve_time_fields() {
    compare(
        r#"
        const T=Temporal.PlainDateTime;
        const d=T.from({year:2024,month:2,day:29,hour:1,minute:2,second:3,
            millisecond:4,microsecond:5,nanosecond:6});
        print(d.toJSON());
        for (const cal of [new Temporal.PlainYearMonth(2024,2,"gregory"),
                           new Temporal.PlainMonthDay(2,29,"gregory"),
                           new Temporal.ZonedDateTime(0n,"UTC","gregory")]) {
            Object.defineProperty(cal,"calendar",{get(){throw "observed"}});
            const next=d.withCalendar(cal).with({minute:9,microsecond:7});
            print(next.calendarId,next.toJSON());
        }
        "#,
        "2024-02-29T01:02:03.004005006\ngregory 2024-02-29T01:09:03.004007006\ngregory 2024-02-29T01:09:03.004007006\ngregory 2024-02-29T01:09:03.004007006",
    );
}
