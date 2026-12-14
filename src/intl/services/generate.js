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
for (const a of "ABCDEFGHIJKLMNOPQRSTUVWXYZ")
    for (const b of "ABCDEFGHIJKLMNOPQRSTUVWXYZ") {
        const l = new Intl.Locale("und-"+a+b);
        if (l.region !== a+b) continue;
        const week = l.getWeekInfo();
        row("regions",l.region,l.getCalendars(),l.getHourCycles(),week.firstDay,
            week.weekend,l.getTimeZones().length ? l.getTimeZones() : "-");
    }
