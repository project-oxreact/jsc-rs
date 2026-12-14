// Fixed iteration order, no clock, randomness, filesystem or host locale input.
let serial = 0;
function check(family, locales, options, duration) {
    const row = {id: ++serial, family, locales, options, duration};
    let phase = "construct";
    try {
        const f = new Intl.DurationFormat(locales,options);
        const r = f.resolvedOptions();
        row.locale = r.locale;
        row.system = r.numberingSystem;
        phase = "format";
        row.text = f.format(duration);
        phase = "parts";
        const parts = f.formatToParts(duration);
        row.fields = parts.map(p=>[p.type,p.value,p.unit]);
        row.join = parts.map(p=>p.value).join("") === row.text;
        phase = "temporal";
        row.temporal = Temporal.Duration.from(duration).toLocaleString(locales,options);
    } catch(e) {row.error=[phase,e.name]}
    print(JSON.stringify(row));
}
const locales=["en-US","de-DE","fr-FR","ar-EG","fa","bn","hi-IN","th-u-nu-thai","ja","da","sr","en-u-nu-adlm","de-u-nu-hanidec"];
const examples=[
    {seconds:1,milliseconds:999,microseconds:999,nanoseconds:999},
    {seconds:-1,milliseconds:-999,microseconds:-999,nanoseconds:-999},
    {milliseconds:-1,microseconds:-5,nanoseconds:-9},
    {seconds:59,milliseconds:995},
    {seconds:0,nanoseconds:1},
    {seconds:9007199254740991,milliseconds:123,microseconds:456,nanoseconds:789},
];
for (const l of locales) {
    for (const n of [undefined,0,2,3,6,9])
        for (const d of examples) check("digital",l,{style:"digital",fractionalDigits:n},d);
    for (const options of [
        {style:"long",milliseconds:"numeric",fractionalDigits:2},
        {seconds:"long",milliseconds:"numeric",fractionalDigits:3},
        {style:"short",microseconds:"numeric",fractionalDigits:4},
        {style:"narrow",nanoseconds:"numeric",fractionalDigits:2},
        {style:"long",minutes:"numeric",seconds:"numeric",fractionalDigits:2},
        {style:"digital",hoursDisplay:"auto",minutesDisplay:"auto",secondsDisplay:"auto",fractionalDigits:0},
        {style:"digital",hours:"short",minutes:"numeric",fractionalDigits:3},
        {years:"long",months:"narrow",weeks:"long",hours:"2-digit",fractionalDigits:2},
    ]) {
        for (const d of [
            {years:1,months:2,weeks:3,days:4,hours:5,minutes:6,seconds:7,milliseconds:8,microseconds:9,nanoseconds:10},
            {days:-1,seconds:-1,milliseconds:-555,microseconds:-55,nanoseconds:-555},
            {seconds:1,milliseconds:5,microseconds:555,nanoseconds:999},
            {hours:1,nanoseconds:1},
        ]) check("mixed",l,options,d);
    }
}
for (const l of ["zz-ZZ","zxx","und","en-XX","fr-XX","es-419","sr-Latn","en-NZ","en-u-nu-foobar","fr-u-nu-arabext","is-IS","sw-KE","ga-IE","cy-GB","yue-HK","zh-Hant-TW","pt-AO","bad_locale",["zz-ZZ","de-DE"],["zz","ga","fr"],["zz","zxx"]])
    for (const options of [{style:"long"},{style:"digital",fractionalDigits:3},{style:"short",numberingSystem:"notreal"}])
        check("fallback",l,options,{days:2,minutes:1,seconds:3,milliseconds:456,microseconds:789});
for (const n of [-1,10,2.9,"2",null])
    check("options","en",{style:"digital",fractionalDigits:n},{seconds:1,milliseconds:235});
for (const d of [{seconds:1.2},{seconds:1,nanoseconds:-1},{seconds:9007199254740992},{}])
    check("invalid","en",{},d);
