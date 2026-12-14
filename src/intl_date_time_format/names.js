// SPDX-License-Identifier: BSD-3-Clause
// Gregorian field text for the portable formatter. See generate.py.
for (const id of ids) {
    function field(type, style, times, extra={}) {
        const f = new Intl.DateTimeFormat(id, {timeZone:"UTC", [type]:style,...extra});
        const values = times.map(t=>f.formatToParts(t).find(p=>p.type===type).value);
        print([id,extra.timeZone==="GMT"?"gmt":extra.day?"format-"+type:type,style,...values].join("\t"));
    }
    const dates = (n, fn)=>Array.from({length:n},(_,i)=>fn(i));
    for (const width of ["long","short","narrow"]) {
        field("month",width,dates(12,m=>Date.UTC(2000,m,1)));
        field("weekday",width,dates(7,d=>Date.UTC(2000,0,2+d)));
        field("month",width,dates(12,m=>Date.UTC(2000,m,1)),{day:"numeric"});
        field("weekday",width,dates(7,d=>Date.UTC(2000,0,2+d)),{day:"numeric"});
        field("era",width,[-1e14,0]);
        field("dayPeriod",width,dates(24,h=>h*3600000));
    }
    const ampm = new Intl.DateTimeFormat(id,{timeZone:"UTC",hour:"numeric",hour12:true});
    print([id,"dayPeriod","am",...[0,43200000].map(t=>ampm.formatToParts(t).find(p=>p.type==="dayPeriod").value)].join("\t"));
    for(const width of ["short","long","shortOffset","longOffset","shortGeneric","longGeneric"])
        {field("timeZoneName",width,[0]);field("timeZoneName",width,[0],{timeZone:"GMT"});}
}
