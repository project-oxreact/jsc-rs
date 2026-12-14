// SPDX-License-Identifier: BSD-3-Clause
use std::{env, process::Command};

fn check(source: &str, expected: &str) {
    for shell in [
        Some(env!("CARGO_BIN_EXE_jsc").into()),
        env::var_os("NATIVE_JSC"),
    ]
    .into_iter()
    .flatten()
    {
        let output = Command::new(&shell).args(["-e", source]).output().unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{shell:?} {source}: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{expected}\n"),
            "{shell:?} {source}"
        );
    }
}

#[test]
fn partial_object_brand_check_precedes_property_access() {
    check(
        include_str!("../evidence/04/link/brands.js"),
        "read calendar
[object Temporal.Duration] 2024-03
read calendar
[object Temporal.Duration] 03-31
read calendar
[object Temporal.Instant] 2024-03
read calendar
[object Temporal.Instant] 03-31
[object Temporal.PlainTime] TypeError
[object Temporal.PlainTime] TypeError
[object Temporal.PlainDateTime] TypeError
[object Temporal.PlainDateTime] TypeError
[object Temporal.ZonedDateTime] TypeError
[object Temporal.ZonedDateTime] TypeError",
    );
}

#[test]
fn references_and_conversions() {
    check(
        r"let Y=Temporal.PlainYearMonth,M=Temporal.PlainMonthDay;
        let y=new Y(2024,2,'iso8601',29), m=new M(2,29,'iso8601',2024);
        print(y.toString(),y.toString({calendarName:'always'}),Y.compare(y,'2024-02'),Y.from(y).equals(y));
        print(m.toJSON(),m.toString({calendarName:'critical'}),m.equals('02-29'),M.from(m).equals(m));
        print(y.toPlainDate({day:31}).toString(),m.toPlainDate({year:2023}).toString());
        let date=new Temporal.PlainDate(2024,2,29);
        print(date.toPlainMonthDay().equals('02-29'),date.toPlainYearMonth().equals('2024-02'));
        print(y.with({monthCode:'M01'}).toString(),m.with({year:2023}).toString())",
        "2024-02 2024-02-29[u-ca=iso8601] 1 true\n02-29 2024-02-29[!u-ca=iso8601] false true\n2024-02-29 2023-02-28\ntrue true\n2024-01 02-28",
    );
}

#[test]
fn observes_fields_before_options() {
    check(
        r"for(let C of [Temporal.PlainYearMonth,Temporal.PlainMonthDay]){
        let reads=[], opts={get overflow(){reads.push('overflow');return 'constrain'}};
        let bag=new Proxy({year:2024,month:{valueOf(){reads.push('number');return 2}},day:29},{get(t,k){reads.push(k);return t[k]}});
        print(C.from(bag,opts).toJSON(),reads.join(','));
        try{C.from({get month(){throw 'abrupt'}},opts)}catch(e){print(e,reads.length)}
    }",
        "2024-02 calendar,month,number,monthCode,year,overflow\nabrupt 6\n02-29 calendar,day,month,number,monthCode,year,overflow\nabrupt 7",
    );
    check(
        r"let Y=Temporal.PlainYearMonth;
        for(let s of ['2024-02-30','-271821-03']) try{Y.from(s,{get overflow(){throw 'options'}})}catch(e){print(e.name||e)}
        let seen=[]; function n(x){return {valueOf(){seen.push(x);return x}}}
        print(new Y(n(2024),n(2),undefined,n(29)).toString(),seen.join(','))",
        "RangeError\noptions\n2024-02 2024,2,29",
    );
}

#[test]
fn slots_and_descriptors() {
    check(
        r"class C extends Temporal.PlainMonthDay{}
        let m=new C(2,29);gc();print(m instanceof C,m.day,m.monthCode,Object.prototype.toString.call(m));
        let y=Temporal.PlainYearMonth.from('2000-02');
        let d=Object.getOwnPropertyDescriptor(Temporal.PlainYearMonth.prototype,'month');
        print(d.enumerable,d.configurable,d.get.name,d.get.length,y.daysInMonth,y.inLeapYear,y.daysInYear);
        for(let o of [m,{},new Proxy(y,{})])try{print(d.get.call(o))}catch(e){print(e.name)}
        try{y.with(m)}catch(e){print(e.name)}
        try{new Temporal.PlainMonthDay(2,29,'iso8601',2023)}catch(e){print(e.name)}",
        "true 29 M02 [object Temporal.PlainMonthDay]\nfalse true get month 0 29 true 366\nTypeError\nTypeError\nTypeError\nTypeError\nRangeError",
    );
}

#[test]
fn calendar_arithmetic() {
    check(
        r"let y=new Temporal.PlainYearMonth(2024,2,'iso8601',29);
        print(y.add('P11M').toString(),y.subtract({years:1,months:2}).toString({calendarName:'always'}));
        print(y.add({months:-14}).toJSON(),y.subtract('-P1Y').toJSON());
        for(let dur of ['P1D','PT1H',{weeks:1},{years:1,months:-1},{months:Infinity},{years:292278002}]){
            try{print(y.add(dur).toString())}catch(e){print(e.name)}
        }
        try{y.subtract({get days(){print('days');return 1}},{get overflow(){print('overflow')}})}catch(e){print(e.name)}",
        "2025-01 2022-12-01[u-ca=iso8601]\n2022-12 2025-02\nRangeError\nRangeError\nRangeError\nRangeError\nRangeError\nRangeError\ndays\noverflow\nRangeError",
    );
}

#[test]
fn locale_calendar_and_brand() {
    check(
        r"let y=new Temporal.PlainYearMonth(2024,2),m=new Temporal.PlainMonthDay(2,3);
        print(y.toLocaleString('en-US-u-ca-iso8601'),m.toLocaleString('fr-FR',{calendar:'iso8601'}));
        print(y.toLocaleString('ar-EG-u-ca-iso8601'));
        try{print(y.toLocaleString('en-US'))}catch(e){print(e.name)}
        try{m.toLocaleString.call({},'en',{get calendar(){print('bad')}})}catch(e){print(e.name)}
        try{m.toLocaleString('en',{get calendar(){print('calendar');return 'iso8601'},get month(){throw 'stop'},get day(){print('bad')}})}catch(e){print(e)}",
        "2024-02 02-03\n٢٠٢٤-٠٢\nRangeError\nTypeError\ncalendar\nstop",
    );
}

#[test]
fn relative_rounding_and_duration_slots() {
    check(
        r"let a=Temporal.PlainYearMonth.from('2024-01'),d=a.until('2025-07');
        gc();
        print(d.toString(),a.since('2025-07').toJSON(),d.sign,d.blank,d.days,Object.prototype.toString.call(d));
        print(a.until('2024-07',{smallestUnit:'year',roundingMode:'halfExpand'}).toString());
        print(a.until('2024-06',{roundingIncrement:3,roundingMode:'ceil'}).toString(),a.until('2025-07',{largestUnit:'month'}).months);
        let b=new Temporal.PlainYearMonth(2024,2,'iso8601',29);
        print(b.until('2024-03').toString(),b.until('2024-03',{roundingIncrement:2,roundingMode:'halfExpand'}).toString());
        let order=[];
        print(a.since('2024-06',new Proxy({roundingIncrement:3,roundingMode:'ceil'},{get(t,k){order.push(k);return t[k]}})).toString(),order.join(','));
        Object.defineProperty(d,'years',{get(){throw 'visible'}});
        print(a.add(d).toString());
        for(let o of [{largestUnit:'month',smallestUnit:'year'},{roundingIncrement:0},{roundingMode:'down'}])try{a.until(a,o)}catch(e){print(e.name)}",
        "P1Y6M -P1Y6M 1 false 0 [object Temporal.Duration]\nPT0S\nP6M 18\nP1M PT0S\n-P3M largestUnit,roundingIncrement,roundingMode,smallestUnit\n2025-07\nRangeError\nRangeError\nRangeError",
    );
}

#[test]
fn iso_locale_patterns() {
    check(
        r"let m=new Temporal.PlainMonthDay(2,3),y=new Temporal.PlainYearMonth(0,2),l='en-US-u-ca-iso8601';
        for(let o of [{month:'long'},{month:'short'},{dateStyle:'medium'},{dateStyle:'short'},{timeZoneName:'long'}])
            print(JSON.stringify([m.toLocaleString(l,o),y.toLocaleString(l,o)]));",
        "[\"\",\"\"]\n[\"Feb\",\"Feb\"]\n[\" 3\",\"1 \"]\n[\"02-03\",\"1-02\"]\n[\"02-03\",\"1-02\"]",
    );
}
