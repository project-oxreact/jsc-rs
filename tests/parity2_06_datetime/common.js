print(Intl.DateTimeFormat.supportedLocalesOf(["fr-FR","zz-ZZ","de-DE-u-nu-arab","ar-EG"]).join(" "));
for(let id of ["en-US","de-DE","fr-FR","ar-EG"]) {
  for(let opts of [
    {timeZone:"UTC"},
    {weekday:"long",year:"numeric",month:"long",day:"numeric",hour:"numeric",minute:"numeric"},
    {dateStyle:"full",timeStyle:"short"},
    {hour:"numeric",minute:"numeric",second:"numeric",fractionalSecondDigits:3,hour12:false,timeZone:"+05:30"},
    {year:"numeric",month:"short",day:"numeric",era:"short"},
    {dayPeriod:"short"},
    {timeZoneName:"long",timeZone:"UTC"}
  ]) {
    let f=Intl.DateTimeFormat(id,opts);
    print(f.format(123),JSON.stringify(f.resolvedOptions()));
    print(JSON.stringify(f.formatToParts(123)));
  }
}
for(let tag of ["en-US-u-nu-arab","de-DE-u-hc-h12","fr-FR-u-nu-deva","en-US-u-ca-iso8601"]) {
  let f=new Intl.DateTimeFormat(tag,{timeZone:"UTC"});
  print(f.format(0),JSON.stringify(f.resolvedOptions()));
}
