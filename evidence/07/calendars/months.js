// Calendar month progress, reference dates, leap-day and leap-month overflow.
for (const calendar of ['hebrew','chinese','dangi','coptic','ethiopic','ethioaa','persian','indian','islamic-civil','islamic-tbla','islamic-umalqura']) {
  let d = new Temporal.PlainDate(2024,3,1,calendar);
  let ym = d.toPlainYearMonth(), md = d.toPlainMonthDay();
  print(calendar, ym.toString(), md.toString(), md.toPlainDate({year:d.year}).toString());
  for (const n of [-17,1,28]) {
    let next = d.add({months:n}), end=ym.add({months:n});
    print(next.toString(),d.until(next,{largestUnit:'years'}).toString(),end.toString(),ym.since(end).toString());
  }
  for (const code of ['M02','M05L','M13']) {
    for (const overflow of ['constrain','reject']) {
      try {print(Temporal.PlainMonthDay.from({calendar,monthCode:code,day:30},{overflow}).toString())}
      catch(e){print(e.name)}
    }
  }
}
