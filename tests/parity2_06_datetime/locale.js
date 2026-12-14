for(let id of ["fr-FR","de-DE","ar-EG","zh-Hant","en-u-sd-inka","en-US-u-rg-thzzzz","en-u-hc-h11-nu-deva","und-Thai","und-CW","und-419","aae-Latn-IT"]) {
  let l=new Intl.Locale(id);
  print(l.toString(),l.maximize().toString(),l.minimize().toString(),l.getCalendars().join(","),l.getHourCycles().join(","),l.getCollations().join(","),l.getNumberingSystems().join(","),JSON.stringify(l.getWeekInfo()),JSON.stringify(l.getTextInfo()));
}
print(new Intl.Locale("en-IN").getTimeZones().join(","),new Intl.Locale("en").getTimeZones());
let order=[];
let l=new Intl.Locale("en-US",new Proxy({firstDayOfWeek:2,variants:"spanglis-oxendict"},{get(t,k){order.push(k);return t[k]}}));
print(order.join(","),l.firstDayOfWeek,l.getWeekInfo().firstDay,l.toString());
for(let o of [{language:"e",get script(){throw "late"}},{firstDayOfWeek:8,get hourCycle(){throw "late"}},{get calendar(){throw "stop"}}])
  try{new Intl.Locale("de",o);print("miss")}catch(e){print(e.name||e)}
for(let method of ["getCalendars","getWeekInfo","getTextInfo","maximize","minimize"])
  try{Intl.Locale.prototype[method].call({});print("miss")}catch(e){print(e.name)}
let first=l.getWeekInfo();first.weekend[0]=42;print(l.getWeekInfo().weekend.join(","));
print(Object.prototype.toString.call(l),Intl.supportedValuesOf.length);
for(let key of ["calendar","timeZone","currency","collation","unit","numberingSystem"]) {
 let a=Intl.supportedValuesOf(key);print(key,a.length,a[0],a[a.length-1]);
}
for (let tag of ["am","am-ET","am-001","en-001","und-001","fr-CA","en-CA","am-001-u-hc-h11"])
  print(tag,new Intl.Locale(tag).getHourCycles().join(","));
