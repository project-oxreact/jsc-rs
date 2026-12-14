const C = Intl.PluralRules;
const p = C.prototype;
print(C.name, C.length, p.select.length, p.selectRange.length, p.resolvedOptions.length);
function check(f) {try { print(f()); } catch(e) { print(e.name); } }
let log=[];
const opts = new Proxy({ type: "ordinal", minimumSignificantDigits: 2 }, {
    get(target,key) {log.push(key); return target[key];}
});
const ordinal = new C("en-US-u-nu-arab",opts);
print(log.join());
print(JSON.stringify(ordinal.resolvedOptions()));
for(let locale of ["en","de","pt-PT","fr","ar","he","pl","ru","hi","bn","it","sv","ja","sl","gv","gv-IM","sl-SI"]) {
  for(let type of ["ordinal","cardinal"]) {
    let pr = new C(locale,{type});
    print(locale,type,pr.resolvedOptions().pluralCategories.join(),
      [NaN,Infinity,-1,-0,0.2,1,1.2,2,3,4,5,6,7,8,9,10,11,12,13,21,22,33,101,1000000].map(v=>pr.select(v)).join(),
      pr.selectRange(1,2),pr.selectRange(2,1));
  }
}
for (let options of [{notation:"compact"},{minimumFractionDigits:1},{maximumFractionDigits:0,roundingMode:"floor"}]) {
    let pr = new C("fr",options);
    print(JSON.stringify(pr.resolvedOptions()));
    print([1,1.5,1000,1e6,1.5e6,1e-6].map(v=>pr.select(v)).join());
}
const cardinal = new C("en",{minimumFractionDigits:1});
print(cardinal.select(1),cardinal.select(1.1));
let other = new C("en");
print(Object.prototype.toString.call(other));
check(()=>C());
check(()=>p.select.call({},1));
check(()=>p.selectRange.call({},1,2));
check(()=>new C("en",{type:"bogus"}));
check(()=>other.selectRange(1,undefined));
check(()=>other.selectRange(NaN,1));
check(()=>other.select(Symbol()));
check(()=>other.select(1n));
let changed=false;
check(()=>other.selectRange({valueOf(){changed=true;return 1}},undefined));
print(changed);
check(()=>other.selectRange({valueOf(){return NaN}}, {valueOf(){print("end");return 1}}));
print(other.selectRange(1n,2n),ordinal.select(9007199254741001n));
print(C.supportedLocalesOf(["sl-SI","gv","gv-IM","sl"]).join());
for (const locale of ["sl","gv"]) {
    let pr = new C(locale,{minimumFractionDigits:1});
    print(pr.resolvedOptions().locale,pr.select(1),pr.selectRange(1,2));
}
