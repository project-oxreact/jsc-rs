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
fn constructor_and_realms() {
    check(
        r#"
        const L=Intl.ListFormat, n=new L();
        print(L.name,L.length,L.supportedLocalesOf.length,n.format.length,n.formatToParts.length,n.resolvedOptions.length);
        print(Object.getOwnPropertyNames(L).join(),Object.getOwnPropertyNames(L.prototype).join());
        print(n instanceof L,Object.isExtensible(n),Object.prototype.toString.call(n),Object.prototype.toString.call(L.prototype));
        print(JSON.stringify(n.resolvedOptions()));
        print(L.supportedLocalesOf(["fr-fr","zxx","fr-FR","en-u-nu-arab"]).join());
        try{L()}catch(e){print(e.name)}
        const g=createGlobalObject(), f=new g.Intl.ListFormat("fr-FR");
        gc();
        print(f instanceof g.Intl.ListFormat,f instanceof L,f.formatToParts(["a"]) instanceof g.Array, f.format(["a","b"]));
        function Custom(){}
        const c=Reflect.construct(L,["es"],Custom);
        print(c instanceof Custom,L.prototype.format.call(c,["a","isla"]));
    "#,
        concat!(
            "ListFormat 0 1 1 1 0\n",
            "supportedLocalesOf,length,name,prototype format,formatToParts,resolvedOptions,constructor\n",
            "true true [object Intl.ListFormat] [object Intl.ListFormat]\n",
            "{\"locale\":\"en-US\",\"type\":\"conjunction\",\"style\":\"long\"}\n",
            "fr-FR,en-u-nu-arab\nTypeError\ntrue false true a et b\ntrue a e isla\n"
        ),
    );
}

#[test]
fn options_and_abrupt_completion() {
    check(
        r#"
        const L=Intl.ListFormat;
        for(const options of [null,true,"x",7,Symbol(),123n]){
            try{new L([],options)}catch(e){print(e.name)}
        }
        let log=[], marker={};
        const opts={get localeMatcher(){log.push("matcher");return "lookup"},
                    get type(){log.push("type");return {toString(){log.push("string");return "bad"}}},
                    get style(){log.push("style");throw marker}};
        try{new L("en",opts)}catch(e){print(e.name,log.join())}
        try{new L("en",{get style(){throw marker}})}catch(e){print(e===marker)}
        let count=0;
        Object.defineProperty(Object.prototype,"localeMatcher",{get(){count++;return "best fit"}});
        for(let arg of [undefined,true,"test",7,Symbol()]) print(L.supportedLocalesOf([],arg).length,count);
    "#,
        concat!(
            "TypeError\nTypeError\nTypeError\nTypeError\nTypeError\nTypeError\n",
            "RangeError matcher,type,string\ntrue\n0 0\n0 1\n0 2\n0 3\n0 4\n"
        ),
    );
}

#[test]
fn iteration_and_closing() {
    check(
        r#"
        let n=new Intl.ListFormat();
        for(let m of [n.format,n.formatToParts]){
            let log=[], iter={
                [Symbol.iterator](){log.push("open");return this},
                next(){log.push("next");return {done:false,value:log.length===2?"a":3}},
                return(){log.push("return");throw "closed"}
            };
            try{m.call({},iter)}catch(e){print(e.name,log.length)}
            try{m.call(n,iter)}catch(e){print(e.name,log.join())}
        }
        print(JSON.stringify(n.format()),JSON.stringify(n.formatToParts(undefined)));
        print(n.format("a🌍"),n.format(new Set(["x","y","z"])));
        print(JSON.stringify(n.formatToParts(["a","","c"])));
        print(n.format(["\ud800"]).charCodeAt(0));
    "#,
        concat!(
            "TypeError 0\nTypeError open,next,next,return\nTypeError 0\nTypeError open,next,next,return\n",
            "\"\" []\na and 🌍 x, y, and z\n",
            r#"[{"type":"element","value":"a"},{"type":"literal","value":", , and "},{"type":"element","value":"c"}]"#,
            "\n55296\n"
        ),
    );
}

#[test]
fn patterns_match_native() {
    let locales: Vec<_> = include_str!("../src/interpreter/object/intl/list_data.tsv")
        .lines()
        .step_by(9)
        .map(|s| s.split_once('\t').unwrap().0)
        .collect();
    let mut script = format!("const locales={locales:?};");
    script.push_str(r#"
        for(const l of locales)for(const type of ["conjunction","disjunction","unit"])
            for(const style of ["long","short","narrow"]){
                const f=new Intl.ListFormat(l,{type,style});
                const result=[];
                for(const a of [[],["🌍"],["A","B"],["a","b","c","d","e"],["a","hijo"],["a","b","ocho"],["a","b","אב"]]){
                    const parts=f.formatToParts(a);
                    if(parts.map(p=>p.value).join("")!==f.format(a))throw new Error(l);
                    result.push(parts);
                }
                print(l,type,style,JSON.stringify(result));
            }
    "#);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), &script);
    assert_eq!(actual.lines().count(), 112 * 9);
    if let Some(shell) = std::env::var_os("NATIVE_JSC") {
        let native = run(&shell, &script);
        assert_eq!(native.lines().count(), actual.lines().count());
        for (a, b) in actual.lines().zip(native.lines()) {
            assert_eq!(a, b)
        }
    }
}

#[test]
fn localized_lists_and_context() {
    check(
        r#"
        const L=Intl.ListFormat;
        const s=new L("es-ES",{type:"unit"});
        for (const last of ["hijo","hierro","isla"]) print(s.format(["uno","dos",last]));
        const d=new L("es",{type:"disjunction"});
        for (const last of ["ocho","11","11:00"]) print(d.format(["siete",last]));
        const h=new L("he");
        print(h.format(["א","ב"]),h.format(["א","b"]));
        print(new L("zh",{type:"unit"}).format(["甲","乙","丙"]));
        print(JSON.stringify(new L("en-US",{type:"unit"}).formatToParts(["1h","2m"])));
    "#,
        concat!(
            "uno, dos e hijo\nuno, dos y hierro\nuno, dos e isla\n",
            "siete u ocho\nsiete u 11\nsiete o 11:00\nא וב א ו-b\n甲乙丙\n",
            r#"[{"type":"element","value":"1h"},{"type":"literal","value":", "},{"type":"element","value":"2m"}]"#,
            "\n"
        ),
    );
}
