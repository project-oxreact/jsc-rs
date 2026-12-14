// SPDX-License-Identifier: BSD-3-Clause
const fmt = new Intl.DateTimeFormat("en-US", {
    timeZone:"Pacific/Apia", calendar:"iso8601", hourCycle:"h23",
    year:"numeric",month:"2-digit",day:"2-digit",hour:"2-digit",
    minute:"2-digit",second:"2-digit",fractionalSecondDigits:3
});
const pairs = [
    [new Temporal.PlainTime(4,5,6,7),new Temporal.PlainTime(8,9,10,11)],
    [new Temporal.PlainDateTime(2011,12,30,6),new Temporal.PlainDateTime(2011,12,30,8)],
    [new Temporal.PlainDateTime(1969,12,31,23,59,59,999,999,999),new Temporal.PlainDateTime(1970,1,1)],
    [new Temporal.PlainDate(2011,12,30),new Temporal.PlainDate(2011,12,30)],
    [new Temporal.Instant(-999999n),new Temporal.Instant(0n)]
];
let reads = 0;
for(const [a,b] of pairs) {
    for (const key of [Symbol.toPrimitive,"valueOf","calendarId","day","hour","timeZoneId"]) {
        Object.defineProperty(a,key,{get(){reads++; throw "poison"}});
    }
    const parts = fmt.formatToParts(a);
    print(fmt.format(a), JSON.stringify(parts));
    fullGC();
    const range = fmt.formatRangeToParts(a,b);
    print(fmt.formatRange(a,b),JSON.stringify(range));
}
function observe(fn) {try {print(fn())} catch(e){print(e.name || e)}}
const z = new Temporal.ZonedDateTime(0n,"UTC");
Object.defineProperty(z, "valueOf",{get(){reads++;throw "poison"}});
observe(()=>fmt.format(z));
observe(()=>fmt.format(new Temporal.PlainDate(2001,2,3,"gregory")));
observe(()=>fmt.formatRange(new Temporal.PlainDate(1999,2,3),new Temporal.PlainDate(2001,2,3,"gregory")));
observe(()=>fmt.formatRange(pairs[0][0],{valueOf(){reads++;return NaN}}));
observe(()=>fmt.formatRange({valueOf(){throw "first"}},z));
observe(()=>fmt.formatRange(z,{valueOf(){throw "second"}}));
observe(()=>fmt.format(Object.create(Temporal.PlainDateTime.prototype)));
observe(()=>fmt.format(new Proxy(new Temporal.PlainTime(),{})));
observe(()=>new Intl.DateTimeFormat("fr",{year:"numeric"}).format(pairs[0][0]));
observe(()=>new Intl.DateTimeFormat("en",{timeStyle:"long"}).format(pairs[1][0]));
print("reads",reads);
