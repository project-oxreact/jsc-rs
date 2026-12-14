// SPDX-License-Identifier: BSD-3-Clause
const peer=$.createRealm().global;
for(const [name,opts] of [["Segmenter",{granularity:"word"}],["DisplayNames",{type:"region"}],
  ["DurationFormat",{}],["NumberFormat",{}],["PluralRules",{}],["RelativeTimeFormat",{}]]){
  const C=Intl[name], Other=peer.Intl[name];
  const left=new C("cy",opts), right=new Other("cy",opts);
  fullGC();
  print(name,left instanceof Other,right instanceof C,right instanceof Other,
        left.resolvedOptions.call(right) instanceof Object,
        right.resolvedOptions.call(left) instanceof peer.Object);
}
for(const tag of ["cy","uk-UA","sl","ar-EG","fr-u-nu-mathbold","mt","lv","zz"]){
  const p=new Intl.PluralRules(tag,{minimumFractionDigits:2});
  const r=new Intl.RelativeTimeFormat(tag,{numeric:"auto"});
  const d=new Intl.DisplayNames(tag,{type:"language",languageDisplay:"standard"});
  print(tag,p.resolvedOptions().locale,p.resolvedOptions().pluralCategories.join(","),
        p.select(1),p.select(2.01),p.select(9876543210987654321n),p.selectRange(1,2),d.of("zh-Hant"));
  print(r.format(-1,"day"),JSON.stringify(r.formatToParts(-12345.6795,"months")));
  const options={style:"unit",unit:"mile-per-second",unitDisplay:"long"};
  print((-2345.5).toLocaleString(tag,options),(9007199254740993n).toLocaleString(tag,options));
  print([1,2n].toLocaleString(tag,options),new Uint32Array([2500]).toLocaleString(tag,options));
}
const f=new Intl.NumberFormat("fa",{signDisplay:"always",numberingSystem:"adlm"});
print(JSON.stringify(f.formatRangeToParts(-12345n,"987654321012345678901.25")));
for(const action of [()=>f.formatRange(NaN,42),()=>new Intl.PluralRules("sl").selectRange(1,NaN),
    ()=>new Intl.RelativeTimeFormat("lv").format(Infinity,"day"),()=>new Intl.DisplayNames("cy",{type:"script"}).of("x")]){
  try{print(action())}catch(e){print(e.name)}
}
let option="word";
const opts={get granularity(){print(option);if(option==="stop")throw 5;return option}};
for(option of ["word","word","stop","grapheme"]){
  try{const s=new Intl.Segmenter("th",opts);print(Array.from(s.segment("ภาษาไทย👩🏾‍🚀"),x=>x.index).join(","))}
  catch(e){print(e)}
}
