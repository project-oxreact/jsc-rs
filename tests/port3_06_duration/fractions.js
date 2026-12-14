// SPDX-License-Identifier: BSD-3-Clause
// Exercise CLDR f, t and v operands after duration precision is applied.
for (const [locale, numberingSystem, precision, ms, ns = 0] of [
    [["zz-u-nu-arab", "sr-Latn-u-nu-arabext"], "roman", 1, -199],
    ["sr-Latn-u-nu-arabext", "latn", 3, -100],
    ["hr-u-nu-foobar", undefined, 2, -229],
    ["is-u-nu-latn", undefined, 3, -100],
    ["is", undefined, 3, -110],
    ["mk-u-nu-arab", undefined, 2, -210],
    ["lv-u-nu-fullwide", undefined, 2, -110],
    ["lv-u-nu-fullwide", undefined, 3, -110],
    ["hsb", "deva", 2, 20],
    ["fil", undefined, 2, 990],
    ["si-u-nu-arabext", undefined, 3, -1],
    ["si-u-nu-arabext", undefined, 3, -101],
    ["bs-u-nu-beng", undefined, 9, 0, 1],
    ["dsb", undefined, 9, 0, -102],
    ["en-u-nu-arab", "notreal", 0, -1]
]) {
    const options = {style:"long", milliseconds:"numeric", fractionalDigits:precision, numberingSystem};
    const f = new Intl.DurationFormat(locale, options);
    const r = f.resolvedOptions();
    const d = {milliseconds:ms, nanoseconds:ns};
    const parts = f.formatToParts(d);
    const text = f.format(d);
    if (parts.map(p=>p.value).join("") !== text) throw Error("parts");
    if (Temporal.Duration.from(d).toLocaleString(locale, options) !== text) throw Error("Temporal");
    print(r.locale, r.numberingSystem, r.fractionalDigits, text);
    print(JSON.stringify(parts.map(p=>[p.type,p.value,p.unit])));
}
const negative = new Intl.DurationFormat("sr-u-nu-latn", {style:"long",milliseconds:"numeric"});
for (const d of [{seconds:-1, milliseconds:1}, {days:1,nanoseconds:-1}]) {
    for (const method of ["format","formatToParts"]) {
        try { negative[method](d); print("miss"); } catch (e) { print(method,e.name); }
    }
}
// Test fallback independently of the chosen unit language. Preserve only
// the effective numbering extension when rebuilding the resolved locale.
for (const localeMatcher of ["lookup","best fit"]) {
    for (const [locales, numberingSystem] of [
        [["zz-u-nu-arab","fa-IR-u-ca-persian-nu-latn-x-test"], "roman"],
        ["ar-EG-u-nu-latn", "arab"],
        ["sr-Latn-u-nu-foobar", "foobar"],
        ["en-US-u-nu-mathbold", "bad_tag"]
    ]) {
        try {
            const options = {localeMatcher, numberingSystem, style:"digital",fractionalDigits:2};
            const f = new Intl.DurationFormat(locales, options);
            const r = f.resolvedOptions();
            const parts = f.formatToParts({seconds:-1, milliseconds:-299});
            print(Intl.DurationFormat.supportedLocalesOf(locales, options).join(","),
                  r.locale, r.numberingSystem, r.seconds, r.fractionalDigits,
                  parts.map(p=>p.value).join(""));
        } catch (e) { print(e.name); }
    }
}
