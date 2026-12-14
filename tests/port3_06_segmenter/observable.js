// SPDX-License-Identifier: BSD-3-Clause
const S = Intl.Segmenter;
let trace = [];
const options = {
    get localeMatcher() { trace.push("match"); return "lookup"; },
    get granularity() { trace.push("granularity"); return {toString(){trace.push("coerce");return "word"}}; }
};
for (let i = 0; i < 2; ++i) {
    const s = new S("de-DE-u-nu-latn", options);
    print(JSON.stringify(s.resolvedOptions()));
}
print(trace.join());
const s = new S(), seg = s.segment("hi"), iter = seg[Symbol.iterator]();
print(Object.getOwnPropertyNames(S).join(), S.name, S.length, S.supportedLocalesOf.length);
print(seg[Symbol.iterator].name, seg[Symbol.iterator].length, iter.next.length, seg.containing.length);
print(S.supportedLocalesOf(["fr-fr","zz","de-DE-u-nu-arab","fr-FR"]).join());
let trap = {toString(){throw "string"}, valueOf(){throw "number"}};
for (const op of [
    () => S(),
    () => new S("en", 0),
    () => new S("en", {localeMatcher:"invalid",get granularity(){throw "late"}}),
    () => new S("en", {granularity:"line"}),
    () => new S("en", {get granularity(){throw "stop"}}),
    () => s.segment.call({},trap),
    () => s.segment(trap),
    () => s.segment(Symbol()),
    () => s.resolvedOptions.call(seg),
    () => seg.containing.call(iter, trap),
    () => seg.containing(trap),
    () => seg.containing(1n),
    () => seg[Symbol.iterator].call(s),
    () => iter.next.call(seg),
]) {
    try {op(); print("miss");} catch(e) {print(e.name || e)}
}
function C(){}
const custom = Reflect.construct(S, ["es"], C);
print(custom instanceof C, S.prototype.segment.call(custom,"hola").containing(3).segment);
const g = createGlobalObject();
const other = new g.Intl.Segmenter("fr");
gc();
print(other instanceof g.Intl.Segmenter, other instanceof S,
      other.segment("a") instanceof g.Object, s.segment.call(other,"b") instanceof Object);
