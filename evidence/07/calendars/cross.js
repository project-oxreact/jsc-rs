// Probe arithmetic eras, reverse eras and the limits of lunar projection.
const calendars = ['buddhist', 'ethioaa', 'ethiopic', 'coptic', 'islamic-civil',
  'islamic-tbla', 'islamic-umalqura', 'persian', 'indian', 'hebrew', 'chinese',
  'dangi', 'gregory', 'japanese', 'roc'];
const years = [-271820,-10001,-10000,-5500,-3762,-3761,-3760,-3759,-3000,
  -1000,0,1,621,622,623,700,1600,1900,1980,2050,10000,10001,275759];
for (let c of calendars) {
  for (let y of years) {
    for (let m of [1,4,9,12]) {
      let d = new Temporal.PlainDate(y,m,13,c);
      try {
        print(c,y,m,d.year,d.month,d.monthCode,d.day,d.daysInMonth,d.daysInYear,
          d.dayOfYear,d.inLeapYear,d.era,d.eraYear,d.toPlainYearMonth().toString(),
          d.toPlainMonthDay().toString());
      } catch (e) {
        print(c,y,m,e.name);
      }
    }
  }
}
