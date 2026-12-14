// SPDX-License-Identifier: BSD-3-Clause
// Only the iterators escape. The Segments and Segmenter objects can die.
function pair(prefix) {
    const s = new Intl.Segmenter("en", {granularity:"word"});
    const segments = s.segment(prefix + "👨‍👧" + "42");
    const a = segments[Symbol.iterator]();
    const b = segments[Symbol.iterator]();
    print(a.next().value.segment, segments.containing(4).segment);
    return [a,b];
}
let [a,b] = pair("abc");
gc();
const first = b.next().value;
let burst = [];
const formatter = new Intl.Segmenter("fr");
for (let n = 0; n < 256; ++n)
    burst.push(formatter.segment("a" + n + "e\u0301")[Symbol.iterator]());
const sparse = burst[127];
burst = null;
gc();
print(a.next().value.segment, b.next().value.segment);
const last = a.next().value;
print(last.index, last.segment, last.isWordLike, a.next().done);
a = null;
gc();
print(JSON.stringify(first), JSON.stringify(last));
print(b.next().value.segment, b.next().done);
gc();
print(b.next().done, b.next().value);
let text = "";
for (const item of sparse) text += item.segment;
print(text);
const empty = formatter.segment("")[Symbol.iterator]();
gc();
print(empty.next().done, empty.next().done);
// ToNumber can re-enter containing and collect before the outer query.
const q = formatter.segment("🇫🇷x");
print(q.containing({valueOf(){ print(q.containing(4).segment); gc(); return 1 }}).segment);
