// SPDX-License-Identifier: BSD-3-Clause
use std::{env, process::Command};

fn paired(script: &str, expected: &str) {
    for shell in [
        Some(env!("CARGO_BIN_EXE_jsc").into()),
        env::var_os("NATIVE_JSC"),
    ]
    .into_iter()
    .flatten()
    {
        let out = Command::new(&shell)
            .env("TZ", "UTC")
            .env("LC_ALL", "C.UTF-8")
            .args(["-e", script])
            .output()
            .unwrap();
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{shell:?}: {out:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("{expected}\n"),
            "{shell:?}"
        );
    }
}

#[test]
fn partial_date_slots_and_parts() {
    paired(
        r#"
        let y=new Temporal.PlainYearMonth(1976,2,"gregory",19);
        let m=new Temporal.PlainMonthDay(2,3,"gregory",1996);
        for(let x of [y,m])for(let k of ["calendarId","day","year","month","valueOf"])
            Object.defineProperty(x,k,{get(){throw "observed"}});
        let f=new Intl.DateTimeFormat("en-US",{timeZone:"UTC"});
        gc();
        for(let v of [y,m,y]){
            print(f.format(v),f.formatToParts(v).map(p=>p.type+"="+p.value).join("|"));
        }
        print(f.format(0));
        for(let o of [{hour:"numeric"},{weekday:"long"},{calendar:"iso8601"}])
            try{print(new Intl.DateTimeFormat("en-US",o).format(y))}catch(e){print(e.name)}
    "#,
        "2/1976 month=2|literal=/|year=1976\n2/3 month=2|literal=/|day=3\n2/1976 month=2|literal=/|year=1976\n1/1/1970\nTypeError\nTypeError\nRangeError",
    );
}

#[cfg(feature = "system-icu")]
#[test]
fn styles_time_zones_and_localized_literals() {
    paired(
        r#"
        let y=new Temporal.PlainYearMonth(1976,2,"gregory"),m=new Temporal.PlainMonthDay(2,3,"gregory");
        for(let [locale,zone] of [["en-US","America/New_York"],["de-AT","Europe/Vienna"]]){
            let f=new Intl.DateTimeFormat(locale,{timeZone:zone});
            for(let v of [y,m]){
                let local=v.toLocaleString(locale,{timeZone:zone,calendar:"gregory"});
                if(local!==f.format(v))throw "calendar projection mismatch";
                print(local,f.formatToParts(v).map(p=>p.value).join(""));
            }
        }
        for(let style of ["short","medium","long"]){
            let f=new Intl.DateTimeFormat("en-US",{dateStyle:style});
            print(f.format(y),f.format(m));
        }
    "#,
        "2/1976 2/1976\n2/3 2/3\n2/1976 2/1976\n3.2. 3.2.\n2/76 2/3\nFeb 1976 Feb 3\nFebruary 1976 February 3",
    );
}

#[test]
fn locale_styles_and_coercion_order() {
    paired(
        r#"
        let ym=new Temporal.PlainYearMonth(1976,11,"gregory",27);
        let md=new Temporal.PlainMonthDay(2,3,"gregory",1996);
        for(let v of [ym,md]){
            let reads=[];
            let opts={
                get timeZone(){reads.push("zone");return "UTC"},
                get month(){reads.push("month");return "long"},
                get dateStyle(){reads.push("style")}
            };
            print(v.toLocaleString("en-US",opts),reads.join(","));
            for(let o of [{dateStyle:"full",timeStyle:"full"},
                          {timeStyle:"short",calendar:"iso8601"},
                          {dateStyle:"long",month:"numeric"}])
                try{print(v.toLocaleString("en-US",o))}catch(e){print(e.name,e.message)}
            try{v.toLocaleString("en-US",{get timeStyle(){throw "abrupt"}})}catch(e){print(e)}
            print(v.toLocaleString("en-US",{calendar:"gregory",timeStyle:undefined}));
        }
    "#,
        "November zone,month,style
TypeError timeStyle is specified while formatting date is requested
TypeError timeStyle is specified while formatting date is requested
TypeError dateStyle and timeStyle may not be used with other DateTimeFormat options
abrupt
11/1976
February zone,month,style
TypeError timeStyle is specified while formatting date is requested
TypeError timeStyle is specified while formatting date is requested
TypeError dateStyle and timeStyle may not be used with other DateTimeFormat options
abrupt
2/3",
    );
}
