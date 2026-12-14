// SPDX-License-Identifier: BSD-3-Clause
const ny = "America/New_York";
for(const [locale, opts, start, end] of [
    ["en-US",{dateStyle:"full"},0,86400000],
    ["en-GB",{dateStyle:"full",timeStyle:"short"},0,3600000],
    ["de-DE",{dateStyle:"short"},0,2764800000],
    ["fr-FR",{month:"long",day:"numeric"},0,32054400000],
    ["ar-EG",{hour:"numeric",dayPeriod:"long",timeZone:ny},1615705199999,1615705200000],
    ["en-US",{hour:"numeric",minute:"numeric",timeZone:ny,timeZoneName:"longOffset"},1636263000000,1636266600000],
    ["de-DE",{hour:"numeric",minute:"numeric",timeZone:"Australia/Lord_Howe"},1601738999999,1601739000000],
    ["ar-EG",{year:"numeric",month:"2-digit",day:"2-digit",hour:"2-digit",minute:"2-digit"},1659085445123,1709185445123],
    ["en-US",{hour:"2-digit",minute:"numeric",second:"numeric",fractionalSecondDigits:3},3600789,123],
    ["en-US-u-nu-arab",{minute:"numeric",second:"numeric",fractionalSecondDigits:2},1012,1123],
    ["ar-EG-u-nu-latn",{minute:"numeric",second:"numeric",fractionalSecondDigits:2},1012,1123],
    ["en-US",{hour:"numeric",minute:"numeric",timeZone:ny,timeZoneName:"long"},1615705199999,1615705200000],
    ["en-US",{hour:"numeric",minute:"numeric",second:"numeric",timeZone:"US/Eastern",timeZoneName:"short"},1615705199999,1615705200000],
    ["fr-FR",{hour:"numeric",minute:"numeric",second:"numeric",timeZone:ny,timeZoneName:"long"},1636263000000,1636266600000],
    ["de-DE",{dateStyle:"short",timeStyle:"medium",timeZone:"Europe/Berlin"},0,3600000],
    ["ar-EG",{hour:"numeric",minute:"numeric",timeZone:"Pacific/Apia",timeZoneName:"longGeneric"},1615705199999,1615705200000],
    ["en-GB",{year:"numeric",month:"numeric",day:"numeric",hour:"numeric",minute:"numeric",
              second:"numeric",timeZone:"Asia/Calcutta",timeZoneName:"short"},1709231139123,1709234739123],
    ["fr-FR",{timeStyle:"short"},0,86400000]
]) {
    const f=new Intl.DateTimeFormat(locale,opts);
    const parts=f.formatRangeToParts(start,end);
    const text=f.formatRange(start,end);
    if(parts.map(p=>p.value).join("")!==text)throw Error("range");
    print(text,JSON.stringify(parts));
    parts[0].source="changed";
    print(f.formatRangeToParts(start,end)[0].source);
}
