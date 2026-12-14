// SPDX-License-Identifier: BSD-3-Clause
const method = Temporal.Duration.prototype.toLocaleString;
const d = Temporal.Duration.from("P2DT3H4M5.6789S");
const other = createGlobalObject();
const foreign = new other.Temporal.Duration(0,0,0,0,1,2,3);
const log = [];
const locales = {get length(){log.push("length");return 1},
                 get 0(){log.push("locale");return "de-DE"}};
const opts = new Proxy({style:"digital",fractionalDigits:3},
    {get(target,k){log.push(k);return target[k]}});
print(method.name,method.length,Object.hasOwn(Temporal.Duration.prototype,"toLocaleString"));
for (const receiver of [{}, Object.create(Temporal.Duration.prototype), new Proxy(d,{})]) {
    try {method.call(receiver,locales,opts); print("miss")} catch(e){print(e.name,log.length)}
}
const expected = new Intl.DurationFormat(locales,opts).format(d);
const order = log.join();
log.length = 0;
function poison(){throw "unexpected JS lookup"}
Object.defineProperty(d,"seconds",{get:poison});
Object.defineProperty(d,"toString",{get:poison});
Object.defineProperty(Intl.DurationFormat.prototype,"format",{get:poison});
Object.defineProperty(Intl,"DurationFormat",{get:poison});
Object.defineProperty(globalThis,"Intl",{get:poison});
gc();
const actual = method.call(d,locales,opts);
print(actual,actual === expected,log.join() === order);
print(log.join());
print(method.call(foreign,"en",{style:"digital"}));
print(other.Temporal.Duration.prototype.toLocaleString.call(d,"en",{style:"short"}));
for (const action of [
    ()=>method.call(d,"en",2),
    ()=>method.call(d,"bad_locale",{get style(){throw "late"}}),
    ()=>method.call(d,"en",{style:"invalid",get years(){throw "late"}}),
    ()=>method.call(d,"en",{get fractionalDigits(){throw "stop"}})
]) {
    try {action();print("miss")} catch(e){print(e.name||e)}
}
