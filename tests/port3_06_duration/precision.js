// SPDX-License-Identifier: BSD-3-Clause
// The plural operand can round to an integer even while the displayed
// decimal retains all nine digits. The neighboring durations distinguish
// this from rounding the quantity itself or stripping visible zeroes.
for (const [locale, seconds, nanoseconds, precision] of [
    ["ar-EG",100000003,7,9], ["ar-EG",100000003,8,9],
    ["ar-u-nu-latn",100000002,999999999,9],
    ["ar",3,9999999,2], ["ar",3,10000000,2],
    ["be",-100000000,-1,9], ["be",-100000000,-8,9],
    ["be",-100000000,-999999999,9],
    ["be",9007199254740991,1000000,3],
    ["ru",21,999999999,0], ["ru",21,999999,3],
    ["pl",22,999999,3], ["sl",101,0,2], ["sr",1,100000000,3],
    ["lv",100000000,1,9], ["lv",100000000,2,9],
    ["lv",9007199254740991,110000000,2],
    ["lt",100000001,1,9],
    ["br",999999,999999999,0], ["br",1000000,999999999,0],
    ["br",1000000,999999,3], ["br",1000000,1000000,3],
    ["br",100000000,1,9], ["br",-2000000,-999,6],
    ["fr",1000000,0,0], ["fr",1000000,0,2]
]) {
    const options = {style:"long", milliseconds:"numeric", fractionalDigits:precision};
    const f = new Intl.DurationFormat(locale,options);
    const d = {seconds,nanoseconds};
    const parts = f.formatToParts(d);
    const text = f.format(d);
    if (parts.map(p=>p.value).join("") !== text) throw Error("parts");
    if (Temporal.Duration.from(d).toLocaleString(locale,options) !== text) throw Error("Temporal");
    print(locale,precision,text,JSON.stringify(parts.map(p=>[p.type,p.value,p.unit])));
}
for (const d of [{years:1000000}, {hours:-1000000}, {milliseconds:2000000}, {nanoseconds:3000000}])
    print(new Intl.DurationFormat("br",{style:"long"}).format(d));
