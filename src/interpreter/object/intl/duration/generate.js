// SPDX-License-Identifier: BSD-3-Clause
// Run in object/intl with "$NATIVE_JSC" duration/generate.js > duration/data.tsv
// Unicode-3.0 (LICENSE-UNICODE), ICU 78.3 / CLDR 48, JSCOnly 6468bf53e0a3.
// Augment the unit patterns for locales in ListFormat without NumberFormat data.
const locales = file => new Set(read(file).trim().split("\n").map(row => row.split("\t")[0]));
const numbers = locales("number_data.tsv");
const ids = {zero:"z",one:"o",two:"t",few:"f",many:"m",other:"x"};
for (const system of Intl.supportedValuesOf("numberingSystem")) {
    const f = new Intl.NumberFormat("en",{numberingSystem:system,useGrouping:false,minimumIntegerDigits:10});
    const digits = f.format(123456789);
    if ([...digits].length !== 10) throw Error(system);
    print(["digits",system,digits].join("\t"));
}
for (const locale of locales("list_data.tsv")) {
    const clock = new Intl.DurationFormat(locale,{style:"digital"});
    const separator = clock.formatToParts({hours:1}).find(p=>p.type==="literal").value;
    const {numberingSystem} = clock.resolvedOptions();
    const symbols = new Intl.NumberFormat(locale,{numberingSystem:"latn",useGrouping:true}).formatToParts(12345.6);
    const symbol = type => symbols.find(p=>p.type===type).value.codePointAt(0).toString(16);
    print(["locale",locale,[numberingSystem,separator,symbol("decimal"),symbol("group")].join("|")].join("\t"));
    if (numbers.has(locale)) continue;
    const rules = new Intl.PluralRules(locale);
    const visible = new Intl.PluralRules(locale,{minimumFractionDigits:1});
    const ints = Array.from({length:200},(_,i)=>i);
    const select = n=>ids[rules.select(n)];
    print([locale,"plural",[ints.map(select),ints.map(i=>ids[visible.select(i)]),ints.map(i=>select(i+.5))].map(v=>v.join("")).join("/")].join("\t"));
    const sample = new Map();
    for (const n of [1.5,5,3,2,1,0,11,100]) if(!sample.has(select(n)))sample.set(select(n),n);
    for (const unit of ["year","month","week","day","hour","minute","second","millisecond","microsecond","nanosecond"]) {
        for (const unitDisplay of ["long","short","narrow"]) {
            const nf = new Intl.NumberFormat(locale,{style:"unit",unit,unitDisplay,useGrouping:false});
            const forms = [...sample].map(([key,n])=>[key,nf.formatToParts(n)
                .filter(p=>p.type!=="decimal"&&p.type!=="fraction")
                .map(p=>p.type==="integer"?"#":p.type[0]+p.value).join("|")]);
            const base = (forms.find(([key])=>key==="x") || forms[0])[1];
            const pattern = [base,...forms.filter(([,v])=>v!==base).map(([k,v])=>k+v)].join(";")
                .replace(/[\s\u061c\u200e\u200f]/g,c=>"\\"+c.charCodeAt(0).toString(16).padStart(4,"0"));
            print([locale,unitDisplay+"/"+unit,pattern].join("\t"));
        }
    }
}
