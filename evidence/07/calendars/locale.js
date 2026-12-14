for(const d of [new Temporal.Instant(0n), new Temporal.PlainDate(2000,3,4),new Temporal.PlainTime(1,2),new Temporal.PlainDateTime(2000,3,4,1,2),new Temporal.ZonedDateTime(0n,"America/New_York"),new Temporal.PlainYearMonth(2010,3,'gregory')]){
 for(const o of [{},{hour:'numeric'},{year:'numeric'},{timeZoneName:'short'},{era:'long'},{timeStyle:"short"},{dateStyle:"short"},{timeZone:'UTC'},{year:"numeric",hour:'numeric'}]){
 try{print(d.constructor.name,JSON.stringify(o),d.toLocaleString('en-US',o))}catch(e){print(e.name,e.message)}
 }
}
