// SPDX-License-Identifier: BSD-3-Clause
for(const tag of ["en-Shaw","und-Cyrl-RO","fr-Cyrl-ZZ","und-Armn-SU","zh-guoyu","art-lojban-fonipa",
                  "en-u-sd-gbeng","en-u-rg-gbzzzz","ar-Latn","ur-Aran","zh-Hani","en-u-fw",
                  "en-u-fw-true","en-u-fw-yes","en-u-co","en-u-co-true","en-u-nu-foo",
                  "en-u-nu-roman","en-u-hc-h12-nu-unknown"]) {
    const l=new Intl.Locale(tag);
    let cycles;
    try {cycles=l.getHourCycles()}catch(e){cycles=e.name}
    print(JSON.stringify([l.toString(),l.maximize().toString(),l.minimize().toString(),
        l.firstDayOfWeek,l.collation,l.numberingSystem,l.getWeekInfo(),l.getTextInfo(),cycles,
        l.getNumberingSystems(),l.getCollations()]));
}
for (const key of ["calendar","collation","numberingSystem","firstDayOfWeek"]) {
    for(const type of ["UNKNOWN","true","yes"]) {
        const l=new Intl.Locale("de",{[key]:type});
        print(key,l.toString(),JSON.stringify(l[key]));
    }
}
for (const tag of ["ja-Latn-hepburn-heploc","ja-Latn-heploc","en-hepburn-heploc",
                   "ja-Latn-hepburn-heploc-alalc97","de-u-ms-imperial-ks-tertiary",
                   "und-u-tz-cnckg","en-u-tz-eire","en-u-tz-est","en-u-tz-zulu"]) {
    try {
        const locale = new Intl.Locale(tag);
        print(locale.toString(),locale.variants,Intl.getCanonicalLocales(tag)[0]);
    } catch(e) {print(e.name)}
}
