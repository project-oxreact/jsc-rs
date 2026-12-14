const D=Temporal.PlainDate;
for(let calendar of ["coptic","ethioaa","ethiopic","hebrew","islamic-civil","islamic-tbla","islamic-umalqura","indian","persian","chinese","dangi","islamicc","islamic","islamic-rgsa"]) {
    for(let year of [-1,0,1,2,3,4,100,1400,2024])try{
        let d=D.from({calendar,year,month:1,day:1});
        print(calendar,year,d.toString(),d.year,d.era,d.eraYear,d.daysInYear,d.monthsInYear,d.inLeapYear);
    }catch(e){print(calendar,year,e.name,e.message)}
}
