let date=new Temporal.PlainDate(2026,1,5);
let other=new Temporal.PlainDate(2026,1,7);
let instant=new Temporal.Instant(-1000001n);
Object.defineProperty(date,"valueOf",{get(){throw "bad valueOf"}});
Object.defineProperty(instant,"valueOf",{get(){throw "bad valueOf"}});
let n=0;
for(let i=0;i<2;i++) {
 let f=new Intl.DateTimeFormat("en-US",{get timeZone(){n++;return "+14:00"},timeZoneName:"long"});
 print(f.format(date),f.formatRange(date,other));
 print(JSON.stringify(f.formatToParts(date)));
 print(JSON.stringify(f.formatRangeToParts(date,other)));
 try{f.formatRange(date,instant)}catch(e){print(e.name)}
 fullGC();
}
print(n);
print(new Intl.DateTimeFormat("en-US",{timeZone:"UTC",second:"numeric",fractionalSecondDigits:3}).format(instant));
try{Intl.DateTimeFormat("en",{hour:"numeric"}).format(date)}catch(e){print(e.name)}
try{Intl.DateTimeFormat("en").format({valueOf(){return undefined}})}catch(e){print(e.name)}
