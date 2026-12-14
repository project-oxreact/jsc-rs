for(let x of [new Temporal.PlainMonthDay(2,29),new Temporal.PlainYearMonth(2024,2)]){
 for(let y of [new Temporal.PlainTime(),new Temporal.PlainDateTime(2001,1,1),{calendar:'iso8601'},{},{month:13}]) {
  try { print(x.with(y,{overflow:'reject'}).toString()) }
  catch(e){ print(e.name,e.line,e.column,e.message) }
 }
}
