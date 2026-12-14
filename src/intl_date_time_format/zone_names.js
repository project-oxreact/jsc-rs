// SPDX-License-Identifier: BSD-3-Clause
// A portable seasonal name inventory. Resolve offsets using the pinned zone
// rules at runtime, and use numeric GMT for offsets without matching names.
// Keep the most recent display form for each post-epoch seasonal offset,
// including daylight observance that has since been abolished.
const samples = [];
for (let year=1970;year<=2026;year++)
    for(const month of [0,3,6,9]) samples.push(Date.UTC(year, month, 15));
function zoneField(id, timeZone, timeZoneName) {
    const f = new Intl.DateTimeFormat(id, {hour:"numeric", timeZone, timeZoneName});
    return t=>f.formatToParts(t).find(p=>p.type==="timeZoneName").value;
}
for (const zone of Intl.supportedValuesOf("timeZone")) {
    const offset = zoneField("en-US",zone,"longOffset");
    const byOffset = new Map();
    for(const t of samples) {
        const [,sign,hour,minute,second="0"] = /^GMT([+-])(\d\d):(\d\d)(?::(\d\d))?$/.exec(offset(t));
        const ms=(sign==="+"?1:-1)*((Number(hour)*60+Number(minute))*60+Number(second))*1000;
        byOffset.set(ms,t);
    }
    const fields = ids.flatMap(id=>["short","long","shortGeneric","longGeneric"]
        .map(width=>zoneField(id,zone,width)));
    for(const [ms,t] of byOffset) {
        const names = fields.map(field=>{
            const name=field(t);
            if(/[\t\n\r]/.test(name))throw Error(name);
            // Offset displays depend on the requested numbering system.
            return /^(?:GMT|UTC|غرينتش)[+−-]/.test(name) ? "" : name;
        });
        if(names.some(Boolean)) print([zone,ms,...names,"."].join("\t"));
    }
}
