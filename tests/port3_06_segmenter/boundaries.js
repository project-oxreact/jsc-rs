// SPDX-License-Identifier: BSD-3-Clause
for (const [locale, granularity, input] of [
    ["en", "grapheme", "e\u0301\r\n👩🏽‍💻🇨🇦🇫🇷한क्ष"],
    ["en", "grapheme", "\ud800x\udc00\0a"],
    ["en", "word", "We're 1,234.50!🛴"],
    ["ja", "word", "日本語 カタカナ。"],
    ["th", "word", "ภาษาไทยดี"],
    ["fr", "sentence", "Été ! Oui.\nFin？"],
    ["en", "sentence", ""]
]) {
    const segments = new Intl.Segmenter(locale, {granularity}).segment(input);
    let copied = "";
    for (const item of segments) {
        if (item.index !== copied.length || item.input !== input) throw Error("offset");
        for (let i = item.index; i < item.index + item.segment.length; ++i) {
            const probe = segments.containing(i);
            if (probe.segment !== item.segment || probe.index !== item.index ||
                probe.isWordLike !== item.isWordLike || probe.input !== input)
                throw Error("containing " + i);
        }
        copied += item.segment;
        print(item.index, JSON.stringify(item.segment), item.isWordLike);
    }
    if (copied !== input || segments.containing(input.length) !== undefined)
        throw Error("round trip");
}
const words = new Intl.Segmenter("en", {granularity:"word"}).segment("can't!");
const a = words[Symbol.iterator](), b = words[Symbol.iterator]();
print(a.next().value.segment, words.containing(5).segment, b.next().value.segment);
print(a.next().value.index, b.next().value.index, a.next().done, a.next().done);
for (const n of [undefined, NaN, -0.75, 1.9, -1, Infinity, 6])
    print(JSON.stringify(words.containing(n)));
let it = new Intl.Segmenter().segment("A🇳🇿")[Symbol.iterator]();
gc();
print(it[Symbol.iterator]() === it, Object.prototype.toString.call(it), it.next().value.segment);
gc();
print(it.next().value.segment, it.next().done);
