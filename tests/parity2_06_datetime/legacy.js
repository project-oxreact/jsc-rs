// SPDX-License-Identifier: BSD-3-Clause
const C=Intl.DateTimeFormat;
const prototype=C.prototype;
const receiver=Object.create(prototype);
print(C.call(receiver,"fr-FR",{timeZone:"UTC"})===receiver,receiver.format(0));
const sym=Object.getOwnPropertySymbols(receiver)[0];
const desc=Object.getOwnPropertyDescriptor(receiver,sym);
print(sym.description,desc.value instanceof C,desc.writable,desc.enumerable,desc.configurable);
fullGC();
const bound=receiver.format;
print(receiver.format===bound,receiver.resolvedOptions().locale);
function check(fn) {try { print(fn()) } catch(e) { print(e.name || e) }}
for(const method of ["formatToParts","formatRange","formatRangeToParts"]) {
    check(()=>receiver[method]({valueOf(){throw "coerced"}},0));
}
check(()=>C.call(receiver,"de"));
const proxy=new Proxy(receiver,{get(target,k){print(k===sym);return target[k]}});
print(prototype.resolvedOptions.call(proxy).locale);
const trapped=new Proxy(receiver,{get(){throw "trap"}});
check(()=>prototype.resolvedOptions.call(trapped));
const second=Object.create(prototype);
C.call(second,"de-DE");
print(Object.getOwnPropertySymbols(second)[0]===sym);
const original=new C("de-DE");
print(C.call(original,"fr-FR")===original,original.resolvedOptions().locale);
check(()=>prototype.resolvedOptions.call({[sym]:desc.value}));
check(()=>prototype.resolvedOptions.call(Object.create(prototype,{[sym]:{value:{}}})));
// A DateTimeFormat receiver must never cause NumberFormat to fetch its symbol.
check(()=>Intl.NumberFormat.prototype.resolvedOptions.call(trapped));
