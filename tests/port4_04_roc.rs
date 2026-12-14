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
fn roc_year_zero_and_nonpositive_era_years() {
    compare(
        r#"
        const {PlainDate:D, PlainYearMonth:Y, PlainMonthDay:M}=Temporal;
        const calendar="roc";
        const one=new D(1912,1,1,"rOc");
        const zero=one.subtract("P1D");
        print(zero.toJSON(),zero.year,zero.era,zero.eraYear,one.year,one.era,one.eraYear);
        for(const [era,eraYear] of [["roc",0],["RoC",-1],["BROC",0],["broc",-1],["broc",4],["roc",89]]) {
            const d=D.from({calendar,era,eraYear,monthCode:"M02",day:29});
            const y=Y.from({calendar,era,eraYear,month:2});
            print(d.toJSON(),d.year,d.era,d.eraYear,d.inLeapYear,y.year,y.era,y.eraYear);
        }
        print(zero.with({era:"roc",eraYear:1}).toJSON(),one.with({year:0}).toJSON());
        print(one.withCalendar("buddhist").year,zero.withCalendar("gregory").eraYear);
        "#,
        "1911-12-31[u-ca=roc] 0 broc 1 1 roc 1
1911-02-28[u-ca=roc] 0 broc 1 false 0 broc 1
1910-02-28[u-ca=roc] -1 broc 2 false -1 broc 2
1912-02-29[u-ca=roc] 1 roc 1 true 1 roc 1
1913-02-28[u-ca=roc] 2 roc 2 false 2 roc 2
1908-02-29[u-ca=roc] -3 broc 4 true -3 broc 4
2000-02-29[u-ca=roc] 89 roc 89 true 89 roc 89
1912-12-31[u-ca=roc] 1911-01-01[u-ca=roc]
2455 1911",
    );
}

#[test]
fn partial_dates_across_the_roc_epoch() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        const calendar="roc", y=Y.from("1911-12-31[u-ca=roc]"), next=y.add("P1M");
        print(y.toJSON(),y.year,y.era,y.eraYear,next.toJSON(),next.era,next.eraYear);
        print(y.until(next).toString(),next.since(y).toString(),next.subtract("P1M").equals(y));
        const m=M.from({calendar,monthCode:"M02",day:29});
        print(m.toJSON(),m.toPlainDate({year:0}).toJSON(),m.toPlainDate({era:"broc",eraYear:4}).toJSON());
        print(m.with({year:0}).day,m.with({year:1}).day,m.with({era:"broc",eraYear:4}).day);
        const leap=D.from({year:1,calendar,month:2,day:29},{overflow:"reject"});
        print(leap.toPlainYearMonth().toJSON(),leap.toPlainMonthDay().equals(m),Y.from(leap).year);
        print(new Y(1912,2,calendar,29).year,new M(2,29,calendar,1912).toJSON());
        print(Y.from({calendar:y,year:-3,month:2}).toPlainDate({day:29}).toJSON());
        "#,
        "1911-12-01[u-ca=roc] 0 broc 1 1912-01-01[u-ca=roc] roc 1
P1M P1M true
1972-02-29[u-ca=roc] 1911-02-28[u-ca=roc] 1908-02-29[u-ca=roc]
28 29 29
1912-02-01[u-ca=roc] true 1
1 1912-02-29[u-ca=roc]
1908-02-29[u-ca=roc]",
    );
}

#[test]
fn incompatible_era_and_year_fields_are_rejected() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        const calendar="roc", date=new D(1912,2,29,calendar), m=date.toPlainMonthDay();
        for(const f of [
            ()=>date.with({era:"broc"}),
            ()=>date.with({eraYear:0}),
            ()=>date.with({year:0,era:"roc",eraYear:1}),
            ()=>date.with({era:"be",eraYear:1}),
            ()=>Y.from({calendar,year:1912,era:"roc",eraYear:1,month:1}),
            ()=>Y.from({calendar,era:"before-roc",eraYear:1,month:1}),
            ()=>m.toPlainDate({year:-1,era:"broc",eraYear:1}),
            ()=>m.with({era:"ce",eraYear:1912}),
            ()=>m.with({year:0},{overflow:"reject"}),
            ()=>D.from({calendar:"gregory",era:"roc",eraYear:1,month:1,day:1}),
            ()=>D.from({calendar:"buddhist",era:"broc",eraYear:1,month:1,day:1}),
            ()=>D.from({calendar,year:0,era:"broc",eraYear:1,month:1,day:1}),
            ()=>D.from({calendar,year:1,era:"broc",eraYear:0,month:1,day:1})
        ]) try {print(f().toJSON())} catch(e){print(e.name,e.message)}
        "#,
        "TypeError year property must be present
TypeError year property must be present
RangeError year is inconsistent with era and eraYear
RangeError era is not valid for this calendar
RangeError year is inconsistent with era and eraYear
RangeError era is not valid for this calendar
RangeError year is inconsistent with era and eraYear
RangeError era is not valid for this calendar
RangeError Day is out of range for the given month
RangeError era is not valid for this calendar
RangeError era is not valid for this calendar
1911-01-01[u-ca=roc]
1912-01-01[u-ca=roc]",
    );
}

#[test]
fn roc_limits_and_leap_years_follow_the_underlying_iso_date() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        const calendar="roc";
        for(const [year,month,day] of [[-273732,4,18],[-273732,4,19],[-1911,2,29],[-11,2,29],[-3,2,29],[0,2,29],[1,2,29],[89,2,29],[273849,9,13],[273849,9,14]]){
            try {
                const d=D.from({calendar,year,month,day},{overflow:"reject"});
                const copy=D.from({calendar,month,day,era:d.era,eraYear:d.eraYear});
                print(d.toJSON(),d.year,d.era,d.eraYear,d.equals(copy));
            } catch(e){print(e.name,e.message)}
        }
        const m=M.from({calendar,monthCode:"M02",day:29});
        for(const year of [-273733,273850,300000,300001]) {
            for(const f of [()=>Y.from({calendar,year,month:2}),()=>m.toPlainDate({year})]){
                try{print(f().toJSON())}catch(e){print(e.name,e.message)}
            }
        }
        for (const year of [300000,300001]) {
            try {print(D.from({year,month:13,day:1,calendar},{overflow:"reject"}).toJSON())}
            catch(e){print(e.name,e.message)}
        }
        "#,
        "RangeError Date is not within representable range
-271821-04-19[u-ca=roc] -273732 broc 273733 true
0000-02-29[u-ca=roc] -1911 broc 1912 true
RangeError Day is out of range for the given month
1908-02-29[u-ca=roc] -3 broc 4 true
RangeError Day is out of range for the given month
1912-02-29[u-ca=roc] 1 roc 1 true
2000-02-29[u-ca=roc] 89 roc 89 true
+275760-09-13[u-ca=roc] 273849 roc 273849 true
RangeError Date is not within representable range
RangeError YearMonth is not within representable range
RangeError Date is not within representable range
RangeError YearMonth is not within representable range
RangeError Date is not within representable range
RangeError YearMonth is not within representable range
RangeError Date is not within representable range
RangeError Date is not within representable range
RangeError Date is not within representable range
RangeError month is out of range for this calendar
RangeError Date is not within representable range",
    );
}

#[test]
fn roc_fields_are_coerced_in_order_and_preserve_exceptions() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        let trace=[];
        const receiver=new M(2,29,"roc");
        function fields(abrupt) {
            return new Proxy({calendar:"rOc",era:"BrOc",eraYear:4.8,year:-3.9,day:29,monthCode:"M02"},{
                get(target,key) {
                    trace.push(key);
                    if(key==="calendar" || target[key]===undefined)return target[key];
                    return {[Symbol.toPrimitive](hint) {
                        trace.push(hint);
                        if(key===abrupt)throw stop;
                        return target[key];
                    }};
                }
            });
        }
        const stop={}, options={get overflow(){trace.push("overflow");return "reject"}};
        for(const f of [obj=>D.from(obj,options),obj=>Y.from(obj,options),obj=>M.from(obj,options),obj=>receiver.toPlainDate(obj)]) {
            for(const abrupt of ["","eraYear"]){
                trace=[];
                try {print(f(fields(abrupt)).toJSON(),trace.join(","))}
                catch(e){print(e===stop,trace.join(","))}
            }
        }
        "#,
        "1908-02-29[u-ca=roc] calendar,day,number,era,string,eraYear,number,month,monthCode,string,year,number,overflow
true calendar,day,number,era,string,eraYear,number
1908-02-01[u-ca=roc] calendar,era,string,eraYear,number,month,monthCode,string,year,number,overflow
true calendar,era,string,eraYear,number
1972-02-29[u-ca=roc] calendar,day,number,era,string,eraYear,number,month,monthCode,string,year,number,overflow
true calendar,day,number,era,string,eraYear,number
1908-02-29[u-ca=roc] era,string,eraYear,number,year,number
true era,string,eraYear,number",
    );
}
