// Wall days, elapsed hours, repeat-midnight transition and offset preference.
for (const input of ['2024-03-09T12:00[America/New_York]', '2024-11-02T12:00[America/New_York]', '2010-03-04T23:10+08:00[Antarctica/Casey]', '2011-12-29T12:00[Pacific/Apia]']) {
  let a=Temporal.ZonedDateTime.from(input).withCalendar('hebrew');
  let b=a.add({days:1});
  print(a.toString(), b.toString(), a.add({hours:24}).toString());
  print(a.until(b,{largestUnit:'day'}).toString(), b.since(a).toString(), a.round('day').toString());
  print(a.with({hour:1}).toString(), a.withPlainTime().toString(), a.subtract({months:1}).toString());
  let log=[];
  let fields=new Proxy({minute:2},{get(t,k){log.push(k);return t[k]}});
  print(a.with(fields).toString(),log.join(','));
  for (let data of [{}, {offset:"+11:65"}, {calendar:"iso8601"}, {day:90}]) {
    try { a.with(data,{overflow:"reject"}); throw "accepted" }
    catch(e){if(!e.name)throw e;print(e.name)}
  }
}
