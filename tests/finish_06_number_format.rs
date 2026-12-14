// SPDX-License-Identifier: BSD-3-Clause
//! Shell regressions recorded with WebKit 6468bf53, ICU 78.3 / CLDR 48.
//! Set NATIVE_JSC to replay every script against the reference as well.

use std::ffi::OsStr;
use std::process::Command;

fn run(shell: &OsStr, script: &str) -> String {
    let out = Command::new(shell).args(["-e", script]).output().unwrap();
    assert!(
        out.status.success(),
        "{shell:?}: {:?}\n{}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn check(script: &str, expected: &str) {
    if let Some(shell) = std::env::var_os("NATIVE_JSC") {
        assert_eq!(run(&shell, script), expected, "reference output");
    }
    assert_eq!(run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), script), expected);
}

#[test]
fn constructor_and_bound_format() {
    check(
        r#"
        const N=Intl.NumberFormat, n=new N(), f=n.format;
        print(typeof N,N.name,N.length,N.supportedLocalesOf.length,n.formatToParts.length,n.resolvedOptions.length);
        print(n instanceof N,n.constructor===N,Object.prototype.toString.call(n),Object.keys(n).length);
        const d=Object.getOwnPropertyDescriptor(N.prototype,"format");
        print(d.enumerable,d.configurable,d.get.name,d.get.length,typeof d.set);
        print(f===n.format,f!==N().format,f.length,JSON.stringify(f.name),f.call({},1234.5));
        const other=createGlobalObject(), x=new other.Intl.NumberFormat("de-DE");
        const detached=N("fr-FR").format;
        gc();
        print(other.Intl.NumberFormat!==N,x instanceof other.Intl.NumberFormat,x instanceof N,
              x.formatToParts(2) instanceof other.Array,x.resolvedOptions() instanceof other.Object);
        print(x.format(1234.5),detached(1234.5),n.format===f);
        function F(){}
        const custom=Reflect.construct(N,["fr"],F);
        print(custom instanceof F,d.get.call(custom)(1234.5));
    "#,
        concat!(
            "function NumberFormat 0 1 1 0\n",
            "true true [object Intl.NumberFormat] 0\n",
            "false true get format 0 undefined\n",
            "true true 1 \"\" 1,234.5\n",
            "true true false true true\n",
            "1.234,5 1\u{202f}234,5 true\n",
            "true 1\u{202f}234,5\n",
        ),
    );
}

#[test]
fn resolved_property_order_and_locale_negotiation() {
    check(
        r#"
        const N=Intl.NumberFormat, n=N();
        print(JSON.stringify(n.resolvedOptions()));
        print(JSON.stringify(N("fr-FR",{minimumSignificantDigits:2,maximumSignificantDigits:4,
            useGrouping:false,roundingMode:"halfEven"}).resolvedOptions()));
        print(JSON.stringify(N("hi-IN",{roundingPriority:"lessPrecision",maximumSignificantDigits:3,
            maximumFractionDigits:1}).resolvedOptions()));
        print(JSON.stringify(N.supportedLocalesOf(["FR-fr","fr-FR","zz","ar-EG-u-nu-latn"])));
        let a=N(["zz",new Intl.Locale("en-u-nu-deva")]);
        print(a.resolvedOptions().locale,a.resolvedOptions().numberingSystem,a.format(1234.5));
        let b=N("en-u-nu-arab",{numberingSystem:"latn"});
        print(b.resolvedOptions().locale,b.format(1234.5));
        const result=n.resolvedOptions();
        const d=Object.getOwnPropertyDescriptor(result,"locale");
        result.locale="changed";
        print(d.enumerable,d.writable,d.configurable,n.resolvedOptions().locale);
    "#,
        concat!(
            "{\"locale\":\"en-US\",\"numberingSystem\":\"latn\",\"style\":\"decimal\",",
            "\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,",
            "\"useGrouping\":\"auto\",\"notation\":\"standard\",\"signDisplay\":\"auto\",",
            "\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",",
            "\"trailingZeroDisplay\":\"auto\"}\n",
            "{\"locale\":\"fr-FR\",\"numberingSystem\":\"latn\",\"style\":\"decimal\",",
            "\"minimumIntegerDigits\":1,\"minimumSignificantDigits\":2,\"maximumSignificantDigits\":4,",
            "\"useGrouping\":false,\"notation\":\"standard\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,",
            "\"roundingMode\":\"halfEven\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"}\n",
            "{\"locale\":\"hi-IN\",\"numberingSystem\":\"latn\",\"style\":\"decimal\",",
            "\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":1,",
            "\"minimumSignificantDigits\":1,\"maximumSignificantDigits\":3,\"useGrouping\":\"auto\",",
            "\"notation\":\"standard\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,",
            "\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"lessPrecision\",",
            "\"trailingZeroDisplay\":\"auto\"}\n",
            "[\"fr-FR\",\"ar-EG-u-nu-latn\"]\n",
            "en-u-nu-deva deva १,२३४.५\n",
            "en 1,234.5\n",
            "true true true en-US\n",
        ),
    );
}

#[test]
fn unicode_parts_and_grouping() {
    check(
        r#"
        const N=Intl.NumberFormat;
        for (let loc of ["fr-FR","ar-EG","hi-IN","bn-BD","fa-IR","es-ES"]) {
            let f=N(loc);
            print(loc,f.format(-12345678.5),f.format(1234),f.format(-0),f.format(NaN),f.format(Infinity));
        }
        print(JSON.stringify(N("ar-EG",{notation:"scientific"}).formatToParts(-.0025)));
        print(JSON.stringify(N("fr",{style:"percent"}).formatToParts(-.125)));
        print(JSON.stringify(N("en",{signDisplay:"always"}).formatToParts(NaN)));
        print(JSON.stringify(N("en").formatToParts(-Infinity)));
        print(JSON.stringify(N("en").formatToParts(-0)));
        const f=N("en-u-nu-arabext"), parts=f.formatToParts(-1234.5);
        const d=Object.getOwnPropertyDescriptor(parts[0],"type");
        print(parts.map(p=>p.value).join("")===f.format(-1234.5),Object.keys(parts[0]).join(),
              d.enumerable,d.writable,d.configurable,Array.isArray(parts));
        parts[0].type="changed";
        print(f.formatToParts(-1234.5)[0].type,f.format(-1234.5));
        for (let useGrouping of [true,false,"min2","auto","false"]) {
            let f=N("es-ES",{useGrouping:useGrouping});
            print(f.resolvedOptions().useGrouping,f.format(1234),f.format(12345));
        }
    "#,
        concat!(
            "fr-FR -12\u{202f}345\u{202f}678,5 1\u{202f}234 -0 NaN ∞\n",
            "ar-EG \u{61c}-١٢٬٣٤٥٬٦٧٨٫٥ ١٬٢٣٤ \u{61c}-٠ ليس\u{a0}رقمًا ∞\n",
            "hi-IN -1,23,45,678.5 1,234 -0 NaN ∞\n",
            "bn-BD -১,২৩,৪৫,৬৭৮.৫ ১,২৩৪ -০ NaN ∞\n",
            "fa-IR \u{200e}−۱۲٬۳۴۵٬۶۷۸٫۵ ۱٬۲۳۴ \u{200e}−۰ ناعدد ∞\n",
            "es-ES -12.345.678,5 1234 -0 NaN ∞\n",
            "[{\"type\":\"literal\",\"value\":\"\u{61c}\"},{\"type\":\"minusSign\",\"value\":\"-\"},",
            "{\"type\":\"integer\",\"value\":\"٢\"},{\"type\":\"decimal\",\"value\":\"٫\"},",
            "{\"type\":\"fraction\",\"value\":\"٥\"},{\"type\":\"exponentSeparator\",\"value\":\"أس\"},",
            "{\"type\":\"literal\",\"value\":\"\u{61c}\"},{\"type\":\"exponentMinusSign\",\"value\":\"-\"},",
            "{\"type\":\"exponentInteger\",\"value\":\"٣\"}]\n",
            "[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"13\"},",
            "{\"type\":\"literal\",\"value\":\"\u{a0}\"},{\"type\":\"percentSign\",\"value\":\"%\"}]\n",
            "[{\"type\":\"plusSign\",\"value\":\"+\"},{\"type\":\"nan\",\"value\":\"NaN\"}]\n",
            "[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"infinity\",\"value\":\"∞\"}]\n",
            "[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"}]\n",
            "true type,value true true true true\n",
            "literal \u{200e}-\u{200e}۱٬۲۳۴٫۵\n",
            "always 1.234 12.345\n",
            "false 1234 12345\n",
            "min2 1234 12.345\n",
            "auto 1234 12.345\n",
            "auto 1234 12.345\n",
        ),
    );
}

#[test]
fn decimal_ties_and_numeric_conversion() {
    check(
        r#"
        const N=Intl.NumberFormat;
        for(let mode of ["halfExpand","halfEven","halfFloor","ceil","trunc"]) {
            let f=N("en",{maximumFractionDigits:2,roundingMode:mode}).format;
            print(mode,f(-0),f("-0"),f(-.0001),f(1.005),f(2.675),f(-1.125),f("1.125"));
        }
        let f=N("en",{minimumFractionDigits:2,maximumFractionDigits:2,roundingIncrement:5,
            trailingZeroDisplay:"stripIfInteger"}).format;
        print(f(3.025),f(2),f(123456789123456789123456789n));
        print(N("en").format("9007199254740993.125"),N("en").format("1.25e3"));
        print(N("en",{signDisplay:"negative"}).format(-0),N("en",{notation:"engineering"}).format(12345));
        print(f({valueOf(){return 1.25}}),f(undefined),f(null));
        try { f(Symbol()) } catch(e) { print(e.name) }
    "#,
        concat!(
            "halfExpand -0 -0 -0 1.01 2.68 -1.13 1.13\n",
            "halfEven -0 -0 -0 1 2.68 -1.12 1.12\n",
            "halfFloor -0 -0 -0 1 2.67 -1.13 1.12\n",
            "ceil -0 -0 -0 1.01 2.68 -1.12 1.13\n",
            "trunc -0 -0 -0 1 2.67 -1.12 1.12\n",
            "3.05 2 123,456,789,123,456,789,123,456,789\n",
            "9,007,199,254,740,993.125 1,250\n",
            "0 12.345E3\n",
            "1.25 NaN 0\n",
            "TypeError\n",
        ),
    );
}

#[test]
fn option_getters_and_abrupt_completion() {
    check(
        r#"
        const N=Intl.NumberFormat;
        let order=[],sentinel={};
        let opts=new Proxy({}, {get(t,k){order.push(k);return t[k]}});
        N("en",opts);print(order.join());
        order=[];
        try { N("en",{get style(){order.push("style");throw sentinel},
                      get currency(){order.push("currency")}}) }
        catch(e){print(e===sentinel,order.join())}
        order=[];
        const n=N("en",{
            get minimumFractionDigits(){order.push("fraction");return {valueOf(){throw sentinel}}},
            get maximumSignificantDigits(){order.push("significant");return {valueOf(){order.push("convert");return 2}}},
            get trailingZeroDisplay(){order.push("trailing")},
            get compactDisplay(){order.push("compact")}
        });
        print(order.join(),n.format(1234));
        for(let o of [null,{localeMatcher:"bad"},{numberingSystem:"a"},{style:"currency"},
            {currency:"ZZ"},{unit:"invalid"},{style:"unit"},{roundingIncrement:3},
            {roundingIncrement:5,maximumSignificantDigits:3},{useGrouping:"bad"},
            {maximumFractionDigits:101},{minimumFractionDigits:3,maximumFractionDigits:2,
               get compactDisplay(){throw sentinel}}]){
            try { N("en",o) } catch(e){print(e.name)}
        }
        try { N("en",{get roundingMode(){return "invalid"},get roundingPriority(){throw sentinel}}) }
        catch(e){ print(e.name) }
        try { N("en",{minimumIntegerDigits:{valueOf(){throw sentinel}}}) }catch(e){print(e===sentinel)}
        Object.prototype.style="percent";
        print(N("en").format(1),N("en",{}).format(1));
    "#,
        concat!(
            "localeMatcher,numberingSystem,style,currency,currencyDisplay,currencySign,unit,unitDisplay,",
            "notation,minimumIntegerDigits,minimumFractionDigits,maximumFractionDigits,minimumSignificantDigits,",
            "maximumSignificantDigits,roundingIncrement,roundingMode,roundingPriority,trailingZeroDisplay,",
            "compactDisplay,useGrouping,signDisplay\n",
            "true style\n",
            "fraction,significant,trailing,convert,compact 1,200\n",
            "TypeError\n",
            "RangeError\n",
            "RangeError\n",
            "TypeError\n",
            "RangeError\n",
            "RangeError\n",
            "TypeError\n",
            "RangeError\n",
            "TypeError\n",
            "RangeError\n",
            "RangeError\n",
            "RangeError\n",
            "RangeError\n",
            "true\n",
            "1 100%\n",
        ),
    );
}

#[test]
fn brand_checks_precede_numeric_conversion() {
    check(
        r#"
        const p=Intl.NumberFormat.prototype, g=Object.getOwnPropertyDescriptor(p,"format").get;
        let converted=0;
        const arg={valueOf(){converted++;return 42}};
        for(let x of [null,{},p,Object.create(p),new Proxy(Intl.NumberFormat(),{})]) {
            try { g.call(x) } catch(e) { print(e.name) }
            try { p.resolvedOptions.call(x) } catch(e) { print(e.name) }
            try { p.formatToParts.call(x,arg) } catch(e) { print(e.name) }
        }
        print(converted);
        const marker={};
        try { Intl.NumberFormat().formatToParts({valueOf(){throw marker}}) }
        catch(e){print(e===marker)}
    "#,
        &("TypeError\n".repeat(15) + "0\ntrue\n"),
    );
}

#[test]
fn snapshot_and_formatter_matrix() {
    let data = include_str!("../src/interpreter/object/intl/number_data.tsv");
    let mut script = String::from("const rows=[");
    for line in data.lines() {
        let mut fields = line.split('\t');
        let locale = fields.next().unwrap();
        let system = fields.next().unwrap();
        script.push_str(&format!("['{locale}','{system}'],"));
    }
    script.push_str(r#"];
        for (let row of rows) {
            let locale=row[0], numberingSystem=row[1];
            const range=new Intl.NumberFormat(locale,{numberingSystem});
            const pairs=[[1,2],[-1,-2],[-1,2],[1,-2],[0,-0],[-1,-1],[1,1],[Infinity,2],[-Infinity,3]];
            print(row.join("/"),pairs.map(p=>range.formatRange(p[0],p[1])).join("|"),
                  JSON.stringify(range.formatRangeToParts(1,-2)));
            for (let style of ["decimal","percent","scientific"]) {
                let f=new Intl.NumberFormat(locale,{
                    numberingSystem,
                    style:style==="percent"?"percent":"decimal",
                    notation:style==="scientific"?"scientific":"standard",
                    signDisplay:"always"
                });
                let n=style==="scientific"?-0.0025:-12345678.5;
                let parts=f.formatToParts(n);
                if (f.resolvedOptions().numberingSystem!==numberingSystem ||
                    parts.map(p=>p.value).join("")!==f.format(n)) throw new Error(row.join());
                print(row.join("/"),style,JSON.stringify(parts),f.format(1234),f.format(NaN),f.format(-Infinity));
            }
        }
    "#);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), &script);
    assert_eq!(actual.lines().count(), 231 * 4);
    if let Some(shell) = std::env::var_os("NATIVE_JSC") {
        let output = Command::new(&shell)
            .current_dir("src/interpreter/object/intl")
            .arg("number_data.js")
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        let generated = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            generated, data,
            "regenerate number_data.tsv with the pinned JSCOnly shell"
        );
        let reference = run(&shell, &script);
        assert_eq!(reference.lines().count(), actual.lines().count());
        for (rust, native) in actual.lines().zip(reference.lines()) {
            assert_eq!(rust, native);
        }
    }
}

#[test]
fn constructor_keys_and_option_conversions() {
    check(
        r#"
        const N=Intl.NumberFormat;
        print(Object.getOwnPropertyNames(N).join());
        print(N("en").format("0x1122334455667788"),N("en").format("0b110"),N("en").format("0o12"));
        print(N("en",{unit:"meter-per-second",useGrouping:{toString(){return false}}}).format(1234));
        try { N("en",{useGrouping:{toString(){return 0}}}) } catch(e) { print(e.name) }
        try { N("en",{roundingPriority:"morePrecision",minimumSignificantDigits:3,maximumSignificantDigits:1,
            minimumFractionDigits:{valueOf(){throw 17}}}) } catch(e) { print(e.name) }
    "#,
        concat!(
            "supportedLocalesOf,length,name,prototype\n",
            "1,234,605,616,436,508,552 6 10\n",
            "1,234\n",
            "RangeError\n",
            "RangeError\n",
        ),
    );
}

#[test]
fn formatter_and_bound_function_are_collectible() {
    check(
        r#"
        function make(){
            const n=Intl.NumberFormat("en");
            return [new WeakRef(n),new WeakRef(n.format)];
        }
        const refs=make();
        releaseWeakRefs();
        gc();
        print(refs[0].deref()===undefined,refs[1].deref()===undefined);
    "#,
        "true true\n",
    );
}

#[test]
fn currency_digits_accounting_and_display() {
    check(
        r#"
        const N=Intl.NumberFormat;
        const f=N("zh-TW",{style:"currency",currency:"usd",currencySign:"accounting",signDisplay:"negative"});
        print(JSON.stringify(f.resolvedOptions()));
        print(JSON.stringify(f.formatToParts(-987)));
        print(f.format(-0),f.format(-0.0001));
        for(let currency of ["jpy","kwd","CLF","XTS"]) {
            const n=N("en-US",{style:"currency",currency,currencyDisplay:"code"});
            print(n.resolvedOptions().currency,n.format(1234.56789),n.format(Infinity));
        }
        const name=N("en",{style:"currency",currency:"USD",currencyDisplay:"name",maximumFractionDigits:0});
        print(name.format(1.2),name.format(1.6));
        const de=N("de",{style:"currency",currency:"USD",currencySign:"accounting",signDisplay:"always"});
        print(de.format(-0),de.format(0));
    "#,
        concat!(
            "{\"locale\":\"zh-TW\",\"numberingSystem\":\"latn\",\"style\":\"currency\",\"currency\":\"USD\",",
            "\"currencyDisplay\":\"symbol\",\"currencySign\":\"accounting\",\"minimumIntegerDigits\":1,",
            "\"minimumFractionDigits\":2,\"maximumFractionDigits\":2,\"useGrouping\":\"auto\",",
            "\"notation\":\"standard\",\"signDisplay\":\"negative\",\"roundingIncrement\":1,",
            "\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"}\n",
            "[{\"type\":\"literal\",\"value\":\"(\"},{\"type\":\"currency\",\"value\":\"US$\"},",
            "{\"type\":\"integer\",\"value\":\"987\"},{\"type\":\"decimal\",\"value\":\".\"},",
            "{\"type\":\"fraction\",\"value\":\"00\"},{\"type\":\"literal\",\"value\":\")\"}]\n",
            "US$0.00 US$0.00\n",
            "JPY JPY\u{a0}1,235 JPY∞\n",
            "KWD KWD\u{a0}1,234.568 KWD∞\n",
            "CLF CLF\u{a0}1,234.5679 CLF∞\n",
            "XTS XTS\u{a0}1,234.57 XTS∞\n",
            "1 US dollar 2 US dollars\n",
            "-0,00\u{a0}$ +0,00\u{a0}$\n",
        ),
    );
}

#[test]
fn unit_fields_and_plural_selection() {
    check(
        r#"
        const N=Intl.NumberFormat;
        const ko=N("ko-KR",{style:"unit",unit:"kilometer-per-hour",unitDisplay:"long"});
        print(JSON.stringify(ko.resolvedOptions()));
        print(JSON.stringify(ko.formatToParts(-12.3)));
        for(let unitDisplay of ["short","narrow","long"]){
            let n=N("de-DE",{style:"unit",unit:"kilometer-per-hour",unitDisplay});
            print(JSON.stringify(n.formatToParts(-0)));
        }
        for(let minimumFractionDigits of [0,1]){
            let n=N("en",{style:"unit",unit:"meter",unitDisplay:"long",minimumFractionDigits,maximumFractionDigits:1});
            print(n.format(1.02),n.format(2),n.format(NaN));
        }
        let n=N("ru",{style:"unit",unit:"hour",unitDisplay:"long"});
        print([1,2,5,21,101,112].map(n.format).join("|"));
    "#,
        concat!(
            "{\"locale\":\"ko-KR\",\"numberingSystem\":\"latn\",\"style\":\"unit\",",
            "\"unit\":\"kilometer-per-hour\",\"unitDisplay\":\"long\",\"minimumIntegerDigits\":1,",
            "\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,\"useGrouping\":\"auto\",",
            "\"notation\":\"standard\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,",
            "\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"}\n",
            "[{\"type\":\"unit\",\"value\":\"시속\"},{\"type\":\"literal\",\"value\":\" \"},",
            "{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"12\"},",
            "{\"type\":\"decimal\",\"value\":\".\"},{\"type\":\"fraction\",\"value\":\"3\"},{\"type\":\"unit\",",
            "\"value\":\"킬로미터\"}]\n",
            "[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"},",
            "{\"type\":\"literal\",\"value\":\" \"},{\"type\":\"unit\",\"value\":\"km/h\"}]\n",
            "[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"},",
            "{\"type\":\"literal\",\"value\":\" \"},{\"type\":\"unit\",\"value\":\"km/h\"}]\n",
            "[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"},",
            "{\"type\":\"literal\",\"value\":\" \"},{\"type\":\"unit\",\"value\":\"Kilometer pro Stunde\"}]\n",
            "1 meter 2 meters NaN meters\n",
            "1.0 meters 2.0 meters NaN meters\n",
            "1 час|2 часа|5 часов|21 час|101 час|112 часов\n",
        ),
    );
}

#[test]
fn compact_thresholds_carry_and_localized_parts() {
    check(
        r#"
        const N=Intl.NumberFormat;
        print(JSON.stringify(N("ja",{notation:"compact"}).resolvedOptions()));
        for(let loc of ["en-IN","ja-JP","ko-KR","de-DE"]){
            const f=N(loc,{notation:"compact"});
            print([0.00159,15.9,159,999.9,9876,98765,100000,98765432,987654321,Infinity].map(f.format).join("|"));
            print(JSON.stringify(f.formatToParts(1234567)));
        }
        const n=N("de",{notation:"compact",compactDisplay:"long"});
        print(n.format(1000000),n.format(2000000));
        print(N("en",{notation:"compact",style:"currency",currency:"USD"}).format(12345));
    "#,
        concat!(
            "{\"locale\":\"ja\",\"numberingSystem\":\"latn\",\"style\":\"decimal\",\"minimumIntegerDigits\":1,",
            "\"minimumFractionDigits\":0,\"maximumFractionDigits\":0,\"minimumSignificantDigits\":1,",
            "\"maximumSignificantDigits\":2,\"useGrouping\":\"min2\",\"notation\":\"compact\",",
            "\"compactDisplay\":\"short\",\"signDisplay\":\"auto\",\"roundingIncrement\":1,",
            "\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"morePrecision\",\"trailingZeroDisplay\":\"auto\"}\n",
            "0.0016|16|159|1K|9.9K|99K|1L|9.9Cr|99Cr|∞\n",
            "[{\"type\":\"integer\",\"value\":\"12\"},{\"type\":\"compact\",\"value\":\"L\"}]\n",
            "0.0016|16|159|1000|9876|9.9万|10万|9877万|9.9億|∞\n",
            "[{\"type\":\"integer\",\"value\":\"123\"},{\"type\":\"compact\",\"value\":\"万\"}]\n",
            "0.0016|16|159|1천|9.9천|9.9만|10만|9877만|9.9억|∞\n",
            "[{\"type\":\"integer\",\"value\":\"123\"},{\"type\":\"compact\",\"value\":\"만\"}]\n",
            "0,0016|16|159|1000|9876|98.765|100.000|99\u{a0}Mio.|988\u{a0}Mio.|∞\n",
            "[{\"type\":\"integer\",\"value\":\"1\"},{\"type\":\"decimal\",\"value\":\",\"},",
            "{\"type\":\"fraction\",\"value\":\"2\"},{\"type\":\"literal\",\"value\":\"\u{a0}\"},",
            "{\"type\":\"compact\",\"value\":\"Mio.\"}]\n",
            "1 Million 2 Millionen\n",
            "$12K\n",
        ),
    );
}

// Exercise regional overrides, code spacing for nonfinite values, currency
// precision, and compact thresholds independently of the generator inputs.
#[test]
fn style_matrix() {
    let mut locales = Vec::new();
    for row in include_str!("../src/interpreter/object/intl/number_data.tsv").lines() {
        let locale = row.split_once('\t').unwrap().0;
        if locales.last() != Some(&locale) {
            locales.push(locale);
        }
    }
    let mut script = format!("const locales={locales:?};");
    script.push_str(r#"
        const styles=[
            {style:"currency",currency:"USD",currencySign:"accounting"},
            {style:"currency",currency:"EUR"},
            {style:"currency",currency:"JPY"},
            {style:"currency",currency:"CAD",currencyDisplay:"narrowSymbol"},
            {style:"currency",currency:"KWD",currencyDisplay:"code"},
            {style:"currency",currency:"USD",currencyDisplay:"name"},
            {style:"unit",unit:"kilometer-per-hour",unitDisplay:"long"},
            {style:"unit",unit:"meter",unitDisplay:"long"},
            {style:"unit",unit:"celsius"},
            {notation:"compact"},{notation:"compact",compactDisplay:"long"}
        ];
        for(let locale of locales) for(let options of styles) {
            const n=Intl.NumberFormat(locale,options);
            const values=[-123456.78,-0,0,1,1.5,2,3,5,11,100,1000,1200,9999,10000,1234567,1e8,1e12,NaN,Infinity];
            const parts=n.formatToParts(values[0]);
            if(parts.map(p=>p.value).join("")!==n.format(values[0])) throw new Error(locale);
            print(locale,JSON.stringify(options),values.map(n.format).join("|"),JSON.stringify(parts));
        }
    "#);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), &script);
    assert_eq!(actual.lines().count(), 53 * 11);
    if let Some(shell) = std::env::var_os("NATIVE_JSC") {
        let reference = run(&shell, &script);
        assert_eq!(reference.lines().count(), actual.lines().count());
        for (rust, native) in actual.lines().zip(reference.lines()) {
            assert_eq!(rust, native);
        }
    }
}

#[test]
fn range_endpoints_and_shared_parts() {
    check(
        r#"
        const N=Intl.NumberFormat, n=N("en");
        print(Object.getOwnPropertyNames(N.prototype).join());
        print(n.formatRange.length,n.formatRangeToParts.length);
        for(let pair of [[23,12],[23n,12n],[23,-Infinity],[23,-0],[0,-0],[Infinity,23],
                         [Infinity,-Infinity],[Infinity,-0],[-0,-1],[-0,-Infinity]])
            print(n.formatRange(pair[0],pair[1]));
        print(JSON.stringify(n.formatRangeToParts(-1,2)));
        print(JSON.stringify(N("ja-JP").formatRangeToParts(1,1.0002)));
        const units=N("en",{style:"unit",unit:"meter",unitDisplay:"long"});
        print(JSON.stringify(units.formatRangeToParts(1,2)));
        print(units.formatRange(2,1),N("en",{style:"currency",currency:"USD"}).formatRange(1,2));
    "#,
        concat!(
            "format,formatRange,formatRangeToParts,formatToParts,resolvedOptions,constructor\n",
            "2 2\n23–12\n23–12\n23–-∞\n23–-0\n0–-0\n∞–23\n∞–-∞\n∞–-0\n-0 – -1\n-0 – -∞\n",
            r#"[{"type":"minusSign","value":"-","source":"startRange"},"#,
            r#"{"type":"integer","value":"1","source":"startRange"},"#,
            r#"{"type":"literal","value":" – ","source":"shared"},"#,
            r#"{"type":"integer","value":"2","source":"endRange"}]"#,
            "\n",
            r#"[{"type":"approximatelySign","value":"約","source":"shared"},"#,
            r#"{"type":"integer","value":"1","source":"shared"}]"#,
            "\n",
            r#"[{"type":"integer","value":"1","source":"startRange"},"#,
            r#"{"type":"literal","value":"–","source":"shared"},"#,
            r#"{"type":"integer","value":"2","source":"endRange"},"#,
            r#"{"type":"literal","value":" ","source":"shared"},"#,
            r#"{"type":"unit","value":"meters","source":"shared"}]"#,
            "\n",
            "2–1 meters $1.00 – $2.00\n",
        ),
    );
}

#[test]
fn range_brand_undefined_and_abrupt_conversions() {
    check(
        r#"
        const n=new Intl.NumberFormat();
        for (let method of [n.formatRange,n.formatRangeToParts]) {
            let log=[], marker={};
            const a={valueOf(){log.push("start");return NaN}};
            const b={valueOf(){log.push("end");throw marker}};
            try{method.call({},a,b)}catch(e){print(e.name,log.length)}
            try{method.call(n,a,undefined)}catch(e){print(e.name,log.length)}
            try{method.call(n,Symbol(),b)}catch(e){print(e.name,log.length)}
            try{method.call(n,a,b)}catch(e){print(e===marker,log.join())}
            for (let pair of [[NaN,1],[2,NaN],[NaN,NaN],["bad",3]]) {
                try{method.call(n,pair[0],pair[1])}catch(e){print(e.name)}
            }
        }
    "#,
        &concat!(
            "TypeError 0\nTypeError 0\nTypeError 0\ntrue start,end\n",
            "RangeError\nRangeError\nRangeError\nRangeError\n"
        )
        .repeat(2),
    );
}
