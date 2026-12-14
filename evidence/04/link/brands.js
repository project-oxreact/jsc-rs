for(let b of [new Temporal.Duration(0), Temporal.Instant.fromEpochMilliseconds(0), new Temporal.PlainTime(),new Temporal.PlainDateTime(2019,5,17),Temporal.ZonedDateTime.from('2019-05-17T12:34Z[UTC]')]){
Object.defineProperty(b,'calendar',{get(){print('read calendar');return undefined}});
Object.defineProperty(b,'month',{value:3});
for(let p of [new Temporal.PlainYearMonth(2024,1),new Temporal.PlainMonthDay(1,31)])try{print(Object.prototype.toString.call(b),p.with(b).toString())}catch(e){print(Object.prototype.toString.call(b),e.name)}
}
