// SPDX-License-Identifier: BSD-3-Clause
const D = Intl.DurationFormat;
let log = [];
const f = new D("en",new Proxy({style:"digital", fractionalDigits:3},{get(t,k){log.push(k); return t[k]}}));
print(log.join());
print(JSON.stringify(f.resolvedOptions()));
log = [];
print(f.format(new Proxy({seconds:{valueOf(){log.push("number"); return 2}}},{get(t,k){log.push(k);return t[k]}})));
print(log.join());
const d = new Temporal.Duration(0,0,0,0,1,2,3,456);
Object.defineProperty(d,"seconds",{get(){throw "shadowed"}});
gc();
print(f.format(d));
for (const action of [
    ()=>D(),
    ()=>new D("en",null),
    ()=>new D("en",{hours:"no",get hoursDisplay(){throw "late"}}),
    ()=>new D("en",{hours:"numeric",minutes:"long",get minutesDisplay(){throw "display"}}),
    ()=>new D("en",{hours:"numeric",minutes:"long",get seconds(){throw "late"}}),
    ()=>new D("en",{fractionalDigits:10}),
    ()=>f.format.call({}, {get days(){throw "late"}}),
    ()=>f.formatToParts.call(f,"bad"),
    ()=>f.format({minutes:-1,seconds:1}),
    ()=>f.format({seconds:2.3,get years(){throw "late"}}),
    ()=>f.format({seconds:1n}),
    ()=>f.format({get hours(){throw "abrupt"}}),
    ()=>f.resolvedOptions.call({}),
]) {
    try {action();print("miss")} catch(e){print(e.name||e)}
}
print(D.supportedLocalesOf(["fr","de-DE","zz","fr"]).join());
const g=createGlobalObject(), other=new g.Intl.DurationFormat("en");
gc();
print(other instanceof D, other.formatToParts({years:2}) instanceof g.Array);
