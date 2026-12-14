// SPDX-License-Identifier: BSD-3-Clause
const C=Intl.NumberFormat, target=Object.create(C.prototype);
print(C.call(target,"de-DE")===target);
const symbol=Object.getOwnPropertySymbols(target)[0];
print(symbol.description,JSON.stringify(Object.getOwnPropertyDescriptor(target,symbol)));
const date=Object.create(Intl.DateTimeFormat.prototype);
Intl.DateTimeFormat.call(date);
print(symbol===Object.getOwnPropertySymbols(date)[0]);
const original=target.format;
fullGC();
print(target.format===original,target.format(1234.25),target.resolvedOptions().locale);
for(const run of [()=>C.call(target),()=>target.formatToParts(1),
    ()=>target.formatRange(1,2),()=>C.prototype.resolvedOptions.call(date),
    ()=>Intl.DateTimeFormat.prototype.resolvedOptions.call(target)]) {
    try{print(run())}catch(e){print(e.name)}
}
for(const roundingIncrement of [25,50,100,200,250,500,1000,2000,2500,5000]) {
    const f=new C("en-US",{roundingIncrement,minimumFractionDigits:4,maximumFractionDigits:4});
    print(roundingIncrement,["1.3125","1.3750","9.9999","0.0039","-12345678901234567890.12345"].map(v=>f.format(v)).join("/"));
}
