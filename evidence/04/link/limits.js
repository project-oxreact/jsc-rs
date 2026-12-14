let Y=Temporal.PlainYearMonth,M=Temporal.PlainMonthDay;
for(let y of ['-271821-04','-271821-05','+275760-09','+275760-08','0000-02','-000001-12','2024-02']) {
  let a=Y.from(y);
  for(let m of [-13,-1,0,1,13]) {try {print(y,m,a.add({months:m}).toJSON())}catch(e){print(y,m,e.name)}}
  for(let day of [1,19,30,31]){try{print(y,day,a.toPlainDate({day}).toString())}catch(e){print(y,day,e.name)}}
}
for(let s of ['-271821-04-01','-271821-04-19','+275760-09-13','+275760-09-30','0000-02-29','2000-02-29','1900-02-29'])for(let C of [Y,M])try{print(s,C.name,C.from(s).toString({calendarName:'always'}))}catch(e){print(s,C.name,e.name)}
