// SPDX-License-Identifier: BSD-3-Clause
// Invoked by generate.py with ICU's zone and locale inventories.
function row(...fields) {
    if (fields.some(s => /[\t\n\r]/.test(s))) throw Error("invalid field");
    print(fields.join("\t"));
}
const primary = new Set(Intl.supportedValuesOf("timeZone"));
for (const zone of [...new Set([...primary,...Object.keys(names)])].sort()) {
    let alias;
    try {
        alias = new Intl.DateTimeFormat("en",{timeZone:zone}).resolvedOptions().timeZone;
    } catch (e) {
        if (e instanceof RangeError && !primary.has(zone)) continue;
        throw e;
    }
    let id = primary.has(alias) ? alias : names[alias];
    if (["Etc/UTC","Etc/GMT","GMT"].includes(id)) id = "UTC";
    if (!primary.has(id) || alias !== zone) throw Error(zone+" -> "+id);
    row("zones",alias,id);
}
for (const k of ["calendar","collation","currency","numberingSystem","unit"])
    row("values",k,Intl.supportedValuesOf(k));
const tags = new Set();
for (const id of locales) {
    const l = new Intl.Locale(id);
    tags.add(l.baseName);
    if (l.region && l.script) tags.add(l.language+"-"+l.region);
}
for (const id of [...tags].sort()) {
    const f = new Intl.DateTimeFormat(id).resolvedOptions();
    if (f.locale !== id) continue;
    const l = new Intl.Locale(id);
    row("locales",id,f.calendar,f.numberingSystem,l.maximize(),l.minimize(),
        l.getCollations(),l.getTextInfo().direction);
}
// "und" can inherit the likely language's clock (e.g. und-001).
// A language with no data gives the region default, then record exceptions.
const clocks = new Map();
function clock(region) {
    const value=new Intl.Locale("zzz-"+region).getHourCycles().join();
    clocks.set(region,value);
    return value;
}
for(let n=0;n<1000;++n){
    const code=String(n).padStart(3,"0");
    const l=new Intl.Locale("und-"+code);
    if(l.region!==code) continue;
    const week=l.getWeekInfo();
    row("regions",code,l.getCalendars(),clock(l.region),week.firstDay,week.weekend,l.getTimeZones().length ? l.getTimeZones() : "-");
}
for (const a of "ABCDEFGHIJKLMNOPQRSTUVWXYZ")
    for (const b of "ABCDEFGHIJKLMNOPQRSTUVWXYZ") {
        const l = new Intl.Locale("und-"+a+b);
        if (l.region !== a+b) continue;
        const week = l.getWeekInfo();
        row("regions",l.region,l.getCalendars(),clock(l.region),week.firstDay,
            week.weekend,l.getTimeZones().length ? l.getTimeZones() : "-");
    }

// Extract base likely subtags even for languages without date patterns.
// Include und + script/region and the more specific date locale overrides.
const likely = new Map();
const scripts = new Set();
function add(id) {
    const l = new Intl.Locale(id);
    const max = l.maximize();
    if (max.script) scripts.add(max.script);
    if (max.baseName !== id) likely.set(id,max.baseName);
}
const letters="abcdefghijklmnopqrstuvwxyz";
for (const a of letters) for (const b of letters) {
    add(a+b);
    add("und-"+(a+b).toUpperCase());
    for (const c of letters) {
        const id=a+b+c;
        const canonical=Intl.getCanonicalLocales(id)[0];
        if (canonical !== id) row("aliases",id,canonical);
        add(id);
    }
}
for(let region=0;region<1000;++region) add("und-"+String(region).padStart(3,"0"));
for(const id of tags) add(id);
for(const script of scripts) add("und-"+script);
for(const id of [...likely.keys()].sort()) row("likely",id,likely.get(id));

const clockKeys = new Set();
for (const tag of tags) {
    const l = new Intl.Locale(tag);
    if (l.region) clockKeys.add(l.language+"-"+l.region);
    clockKeys.add(l.language+"-001");
    clockKeys.add(l.language+"-ZZ");
}
for (const region of clocks.keys()) clockKeys.add("und-"+region);
for (const tag of [...clockKeys].sort()) {
    const l = new Intl.Locale(tag);
    const value = l.getHourCycles().join();
    if (value !== clocks.get(l.region)) row("clocks",tag,value);
}
