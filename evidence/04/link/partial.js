let Y=Temporal.PlainYearMonth,M=Temporal.PlainMonthDay;
for(let bag of [Temporal.PlainDateTime.from('2019-05-17T12:34'),Temporal.PlainTime.from('12:34'),Temporal.ZonedDateTime.from('2019-05-17T12:34Z[UTC]'),new Temporal.PlainDate(2019,5,17),new Y(2020,2),new M(2,29),new Temporal.Duration(1),Temporal.Instant.fromEpochMilliseconds(0)]){
for(let p of [new Y(2024,2),new M(2,29)]) {
try{print(Object.prototype.toString.call(bag),p.with(bag).toJSON())}catch(e){print(Object.prototype.toString.call(bag),e.name)}
}}
for(let year of [-999999,-1000000,1000000000000005,1000000000000004,2147483652,-2147483651])for(let overflow of ['constrain','reject'])try{print(year,overflow,M.from({year,monthCode:'M02',day:29},{overflow}).toJSON())}catch(e){print(year,overflow,e.name)}
