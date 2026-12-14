// SPDX-License-Identifier: BSD-3-Clause
// Repeat identical reads across GC. Re-enter the same constructor from
// the getter and change a single field before the next lookup.
const log=[];
function run(name,key,values,defaults,show){
  const C=Intl[name];
  const locales={get length(){log.push("length");return 1},get 0(){log.push("tag");return "en-US"}};
  let i=0;
  const options={...defaults,get [key](){
    log.push(key);
    if(i===1){new C("en-US",defaults);fullGC()}
    if(i===3)throw "stop";
    return values[i===2?1:0];
  }};
  let first;
  for(;i<5;i++){
    log.length=0;
    try{
      const format=new C(locales,options);
      if(i===0) first=format;
      const ro=format.resolvedOptions();
      ro[key]="changed";
      print(name,i,log.join("/"),format===first,format.resolvedOptions()[key],show(format));
    }catch(e){print(name,log.join("/"),e.name||e)}
  }
  let observed=false;
  try{C.prototype.resolvedOptions.call(new Proxy(first,{get(){observed=true}}))}
  catch(e){print(name,e.name,observed)}
  fullGC();
  print(name,show(first));
}
run("NumberFormat","signDisplay",["auto","always"],{},f=>f.format(1234));
run("DurationFormat","secondsDisplay",["auto","always"],{},f=>f.format({minutes:1}));
run("PluralRules","minimumFractionDigits",[0,2],{},f=>f.select(1));
run("RelativeTimeFormat","numeric",["always","auto"],{},f=>f.format(-1,"day"));
run("DisplayNames","fallback",["code","none"],{type:"currency"},f=>f.of("XZZ"));
const first=new Intl.NumberFormat("en").format;
first.extra=42;
for (let i=0;i<32;i++) new Intl.NumberFormat("en",{maximumFractionDigits:i});
fullGC();
print(first(1000),first.extra,new Intl.NumberFormat("en").format.extra);
