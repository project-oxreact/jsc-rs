// SPDX-License-Identifier: BSD-3-Clause
// Exercise shared digit data, explicit symbol overrides, denominator-first
// locales, inflected compounds and exceptions with real currency names.
for(const [tag,system] of [["en","adlm"],["de","arabext"],["fr","mathbold"],["ja","hanidec"]]){
    const number=new Intl.NumberFormat(tag,{numberingSystem:system});
    const relative=new Intl.RelativeTimeFormat(tag,{numberingSystem:system});
    print(number.resolvedOptions().numberingSystem,number.format(-1234567890.25),
          relative.resolvedOptions().numberingSystem,relative.format(-12345,"days"));
}
for(const tag of ["en","ru","ko","bn","de","ar","fr"]) {
    for(const unit of ["mile-per-second","acre-per-day","meter-per-second","kilobyte-per-hour"]){
        const options={style:"unit",unit,unitDisplay:"long"};
        print(tag,unit,[1,2,5].map(n=>n.toLocaleString(tag,options)).join("/"));
    }
}
for(const locale of ["en","de","fr","ja"]){
    const names=new Intl.DisplayNames(locale,{type:"currency",fallback:"none"});
    print(locale,names.of("AFN"),names.of("BWP"),names.of("XZZ"));
}
