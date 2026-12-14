// SPDX-License-Identifier: BSD-3-Clause
for (const [locale, options, d] of [
    ["en", {}, {years:2, months:3, weeks:1, hours:2, milliseconds:3, microseconds:4, nanoseconds:5}],
    ["es", {style:"long",days:"short", hours:"narrow"}, {days:0, hours:1, minutes:4}],
    ["de-DE", {style:"digital",fractionalDigits:4}, {days:-1,hours:-2,minutes:-3,seconds:-4,milliseconds:-123,microseconds:-789}],
    ["fr", {style:"long"}, "P1Y2M3DT4H5M6S"],
    ["en", {style:"digital",hoursDisplay:"auto"}, {seconds:-2, nanoseconds:-1}],
    ["en", {style:"digital"}, {seconds:-1}],
    ["en", {minutes:"numeric", seconds:"numeric"}, {days:1,hours:4,minutes:2,seconds:7}],
    ["en", {style:"digital",fractionalDigits:9}, {hours:1000,minutes:5,nanoseconds:123456789}],
    ["en", {seconds:"long",milliseconds:"numeric", fractionalDigits:2}, {milliseconds:999}],
    ["en", {style:"digital",numberingSystem:"arab"}, "PT1H2M3.456S"],
    ["en", {}, {seconds:0}],
]) {
    const f = new Intl.DurationFormat(locale, options);
    const text = f.format(d);
    const parts = f.formatToParts(d);
    if (parts.map(p=>p.value).join("") !== text) throw Error("parts");
    print(text);
    print(JSON.stringify(parts));
}
for (const locale of ["sr", "da", "en-u-nu-adlm", "de-u-nu-hanidec"]) {
    const f = new Intl.DurationFormat(locale,{style:"digital"});
    print(f.resolvedOptions().locale, f.format({days:2,hours:1,seconds:2,milliseconds:23}));
}
