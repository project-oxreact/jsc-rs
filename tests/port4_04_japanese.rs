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
fn era_boundaries_and_year_month_reference_days() {
    compare(
        r#"
        const {PlainDate:D, PlainYearMonth:Y, PlainMonthDay:M}=Temporal;
        const calendar="japanese";
        function fields(d){return [d.year,d.era,d.eraYear].join("/")}
        for(const [year,month,day] of [[1,1,1],[1873,1,1],[1912,7,30],[1926,12,25],[1989,1,8],[2019,5,1]]){
            const d=new D(year,month,day,"JaPaNeSe");
            const prev=d.subtract("P1D");
            print(prev.toJSON(),fields(prev),fields(d),prev.add("P1D").equals(d));
            const y=d.toPlainYearMonth();
            print(fields(y),fields(Y.from(d)),fields(new Y(year,month,calendar,day)),y.toPlainDate({day}).equals(d));
        }
        "#,
        "0000-12-31[u-ca=japanese] 0/bce/1 1/ce/1 true
1/ce/1 1/ce/1 1/ce/1 true
1872-12-31[u-ca=japanese] 1872/ce/1872 1873/meiji/6 true
1873/meiji/6 1873/meiji/6 1873/meiji/6 true
1912-07-29[u-ca=japanese] 1912/meiji/45 1912/taisho/1 true
1912/meiji/45 1912/meiji/45 1912/taisho/1 true
1926-12-24[u-ca=japanese] 1926/taisho/15 1926/showa/1 true
1926/taisho/15 1926/taisho/15 1926/showa/1 true
1989-01-07[u-ca=japanese] 1989/showa/64 1989/heisei/1 true
1989/showa/64 1989/showa/64 1989/heisei/1 true
2019-04-30[u-ca=japanese] 2019/heisei/31 2019/reiwa/1 true
2019/reiwa/1 2019/reiwa/1 2019/reiwa/1 true",
    );
}

#[test]
fn era_input_resolves_the_year_then_the_actual_date_selects_the_era() {
    compare(
        r#"
        const {PlainDate:D,PlainMonthDay:M,PlainYearMonth:Y}=Temporal;
        const calendar="japanese";
        for(const [era,eraYear,month,day] of [
            ["meiji",1,10,23],["meiji",6,1,1],["TAISHO",1,7,29],["Taisho",1,7,30],
            ["showa",1,12,24],["showa",1,12,25],["heisei",1,1,7],["heisei",1,1,8],
            ["heisei",31,5,1],["reiwa",1,4,30],["reiwa",0,5,1],["reiwa",-1,5,1],
            ["reiwa",2,2,29],["ad",1872,2,29],["BCE",1,2,29],["bc",2,1,1]
        ]) {
            const d=D.from({calendar,era,eraYear,month,day},{overflow:"reject"});
            print(d.toString({calendarName:"never"}),d.era,d.eraYear,d.inLeapYear);
        }
        "#,
        "1868-10-23 ce 1868 true
1873-01-01 meiji 6 false
1912-07-29 meiji 45 true
1912-07-30 taisho 1 true
1926-12-24 taisho 15 false
1926-12-25 showa 1 false
1989-01-07 showa 64 false
1989-01-08 heisei 1 false
2019-05-01 reiwa 1 false
2019-04-30 heisei 31 false
2018-05-01 heisei 30 false
2017-05-01 heisei 29 false
2020-02-29 reiwa 2 true
1872-02-29 ce 1872 true
0000-02-29 bce 1 true
-000001-01-01 bce 2 false",
    );
}

#[test]
fn updates_and_partial_projections_recompute_the_era() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        const calendar="japanese";
        function show(v){print(v.toJSON(),v.year,v.era,v.eraYear)}
        const last=D.from({calendar,era:"showa",eraYear:64,year:1989,month:1,day:7});
        show(last.with({day:8}));
        show(last.with({monthCode:"M02"}));
        show(last.with({era:"REIWA",eraYear:1}));
        show(Y.from({calendar,era:"heisei",eraYear:1,month:1}));
        show(Y.from("1926-12-25[u-ca=japanese]"));
        const y=Y.from({calendar,era:"reiwa",eraYear:1,month:4});
        show(y);
        show(y.add("P1M"));
        show(y.with({month:5}));
        print(y.until(y.add("P1M")).toString());
        const md=M.from({calendar,era:"reiwa",eraYear:2,month:2,day:29});
        print(md.toJSON(),md.with({era:"heisei",eraYear:31}).toJSON());
        show(md.toPlainDate({era:"heisei",eraYear:31}));
        show(md.toPlainDate({era:"bc",eraYear:1}));
        show(new Y(1989,1,calendar,8).toPlainDate({day:7}));
        "#,
        "1989-01-08[u-ca=japanese] 1989 heisei 1
1989-02-07[u-ca=japanese] 1989 heisei 1
2019-01-07[u-ca=japanese] 2019 heisei 31
1989-01-01[u-ca=japanese] 1989 showa 64
1926-12-01[u-ca=japanese] 1926 taisho 15
2019-04-01[u-ca=japanese] 2019 heisei 31
2019-05-01[u-ca=japanese] 2019 reiwa 1
2019-05-01[u-ca=japanese] 2019 reiwa 1
P1M
1972-02-29[u-ca=japanese] 1972-02-28[u-ca=japanese]
2019-02-28[u-ca=japanese] 2019 heisei 31
0000-02-29[u-ca=japanese] 0 bce 1
1989-01-07[u-ca=japanese] 1989 showa 64",
    );
}

#[test]
fn invalid_and_conflicting_era_fields() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        const calendar="japanese", d=new D(2019,5,1,calendar), y=d.toPlainYearMonth(), m=d.toPlainMonthDay();
        for(const f of [
            ()=>d.with({era:"heisei"}),
            ()=>y.with({eraYear:1}),
            ()=>d.with({year:2019,era:"reiwa",eraYear:2}),
            ()=>y.with({year:2018,era:"heisei",eraYear:31}),
            ()=>m.toPlainDate({year:1,era:"reiwa",eraYear:1}),
            ()=>d.with({era:"roc",eraYear:1}),
            ()=>y.with({era:"shōwa",eraYear:1}),
            ()=>m.toPlainDate({era:"be",eraYear:1}),
            ()=>D.from({calendar,month:2,day:29,era:"reiwa",eraYear:1},{overflow:"reject"}),
            ()=>Y.from({calendar,era:"reiwa",eraYear:300001,month:1}),
            ()=>D.from({calendar,era:"unknown",eraYear:1,day:1}),
            ()=>D.from({calendar:"gregory",era:"reiwa",eraYear:1,month:1,day:1})
        ])try{print(f().toJSON())}catch(e){print(e.name,e.message)}
        "#,
        "TypeError year property must be present
TypeError year property must be present
RangeError year is inconsistent with era and eraYear
RangeError year is inconsistent with era and eraYear
RangeError year is inconsistent with era and eraYear
RangeError era is not valid for this calendar
RangeError era is not valid for this calendar
RangeError era is not valid for this calendar
RangeError Day is out of range for the given month
RangeError eraYear is not within representable range
TypeError month or monthCode property must be present
RangeError era is not valid for this calendar",
    );
}

#[test]
fn era_coercion_precedes_options_and_preserves_abrupt_completion() {
    compare(
        r#"
        const {PlainDate:D,PlainYearMonth:Y,PlainMonthDay:M}=Temporal;
        const calendar="japanese", trace=[], stop={};
        const receiver=new M(5,1,calendar);
        function fields(fail) {
            return new Proxy({calendar,year:2019,era:"HEISEI",eraYear:31.6,day:1,monthCode:"M05"},{
                get(o,k) {
                    trace.push(k);
                    if(k==="calendar" || o[k]===undefined)return o[k];
                    return {[Symbol.toPrimitive](hint){
                        trace.push(hint);
                        if(k===fail)throw stop;
                        return o[k];
                    }};
                }
            });
        }
        const opts={get overflow(){trace.push("overflow");return "reject"}};
        for(const f of [a=>D.from(a,opts),a=>Y.from(a,opts),a=>M.from(a,opts),a=>receiver.toPlainDate(a)]) {
            for(const fail of ["","eraYear"]){
                trace.length=0;
                try {const v=f(fields(fail));print(v.toJSON(),v.era,trace.join(","))}
                catch(e){print(e===stop,trace.join(","))}
            }
        }
        "#,
        "2019-05-01[u-ca=japanese] reiwa calendar,day,number,era,string,eraYear,number,month,monthCode,string,year,number,overflow
true calendar,day,number,era,string,eraYear,number
2019-05-01[u-ca=japanese] reiwa calendar,era,string,eraYear,number,month,monthCode,string,year,number,overflow
true calendar,era,string,eraYear,number
1972-05-01[u-ca=japanese] undefined calendar,day,number,era,string,eraYear,number,month,monthCode,string,year,number,overflow
true calendar,day,number,era,string,eraYear,number
2019-05-01[u-ca=japanese] reiwa era,string,eraYear,number,year,number
true era,string,eraYear,number",
    );
}
