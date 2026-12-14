// SPDX-License-Identifier: BSD-3-Clause
const keys = ["localeMatcher","calendar","numberingSystem","hour12","hourCycle","timeZone",
  "weekday","era","year","month","day","dayPeriod","hour","minute","second",
  "fractionalSecondDigits","timeZoneName","formatMatcher","dateStyle","timeStyle"];
const fail = {};
for (const last of keys) {
    const seen=[];
    const options=new Proxy({}, {get(_, key){
        seen.push(key);
        if(key===last) throw fail;
    }});
    try {new Intl.DateTimeFormat("fr-FR",options);throw "missed"}
    catch(e){if(e!==fail)throw e}
    print(seen.join(" "));
}
for(const value of ["lookup","best fit","invalid",null,fail]){
    try {
        const locales=Intl.DateTimeFormat.supportedLocalesOf(["zz","de-DE-u-nu-arab","fr-FR"],{
            get localeMatcher(){print("matcher");if(value===fail)throw fail;return value},
            get hourCycle(){throw "later"}
        });
        print(locales.join(","));
    }catch(e){ print(e===fail?"sentinel":e.name); }
}
for(const method of ["toLocaleString","toLocaleDateString","toLocaleTimeString"]){
    for (const value of [NaN,0]) {
        try {print(new Date(value)[method]("fr-FR",{get timeZone(){throw fail}}))}
        catch(e){print(e===fail?"sentinel":e.name)}
    }
}
