// SPDX-License-Identifier: BSD-3-Clause
// Extract field order, numeric widths, literals and source spans from
// pinned ICU through JSC. No example dates or rendered field values are
// stored. Date and clock patterns are factored as in patterns.tsv.
function options(key) {
    if (key.includes("-")) {
        const [name, style] = key.split("-");
        return {[name+"Style"]:style};
    }
    const result = {};
    for(const match of key.matchAll(/(.)\1*/g)) {
        const ch=match[1], n=match[0].length;
        if (ch==="z") { result.timeZoneName="short"; continue; }
        const name=({E:"weekday",G:"era",y:"year",M:"month",d:"day",j:"hour",h:"hour",H:"hour",
                     m:"minute",s:"second",B:"dayPeriod",S:"fractionalSecondDigits"})[ch];
        if (!name) throw Error(key);
        if (ch==="h" || ch==="H") result.hour12=ch==="h";
        result[name] = ch==="S" ? n : n>=3 || "EGB".includes(ch)
            ? n===5?"narrow":n===4?"long":"short"
            : n===2?"2-digit":"numeric";
    }
    return result;
}
const fields = {era:"G",year:"y",month:"M",day:"d",weekday:"E",
                hour:"h",minute:"m",second:"s",fractionalSecond:"S",
                dayPeriod:"a",timeZoneName:"z"};
const longEra = new Intl.DateTimeFormat(locale, {era:"long",timeZone:"UTC"})
    .formatToParts(0).find(p=>p.type==="era")?.value;
function layout(f, from, to) {
    const parts=f.formatRangeToParts(from,to);
    if (parts.every(p=>p.source==="shared")) return "-";
    return parts.map(({type,value,source})=>{
        const side=({startRange:"<",endRange:">",shared:"="})[source];
        if (!side || /[|\n\t\r]/.test(value)) throw Error(value);
        if (type==="literal") {
            return side+":"+value;
        }
        const field=fields[type];
        if (!field) throw Error(type);
        if (field==="G" && value===longEra) return side+"G4";
        const width = /[Mdhmsy]/.test(field) && /^\p{Nd}+$/u.test(value) ? value.length : "";
        return side+field+width;
    }).join("|")+"|";
}
const start=Date.UTC(2014,1,3,1,2,3,123);
const dates=[Date.UTC(2015,1,3,1,2,3,123), Date.UTC(2014,2,3,1,2,3,123), start+86400000];
const times=[86400000,43200000,3600000,60000,1000,456].map(t=>start+t);
for(const key of keys) {
    const clock=/^[jHhmBsS]|^time-/.test(key);
    const f=new Intl.DateTimeFormat(locale,{...options(key),timeZone:"UTC"});
    print([key,...(clock?times:dates).map(to=>layout(f,start,to))].join("\t"));
}
