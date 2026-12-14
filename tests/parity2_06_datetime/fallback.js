// SPDX-License-Identifier: BSD-3-Clause
// Exercise matching before option overrides, actual digits, and a warm call.
const stamp = Date.UTC(2020, 1, 29, 18, 1, 52, 789);
for (const [locales, numberingSystem] of [
    [["zz-ZZ", "en-US"], undefined],
    ["de-DE", undefined],
    [["zz", "fr-FR-u-nu-hanidec"], "roman"],
    ["en-US-u-nu-mathbold", undefined],
    ["ar-EG", undefined],
    ["ar-EG-u-nu-arab", "latn"],
    ["de-DE-u-nu-arabext", "arab"],
    ["fr-FR-u-nu-foobar", undefined],
    [["zz-ZZ", "und"], "thai"]
]) {
    const f = new Intl.DateTimeFormat(locales, {
        localeMatcher:"lookup", numberingSystem, timeZone:"+05:30",
        year:"numeric", month:"2-digit", day:"2-digit",
        hour:"2-digit", minute:"2-digit", second:"2-digit", fractionalSecondDigits:3
    });
    print(JSON.stringify(f.resolvedOptions()));
    const text = f.format(stamp);
    const parts = f.formatToParts(stamp);
    if (text !== f.format(stamp) || parts.map(p=>p.value).join("") !== text) throw Error("parts");
    print(text, JSON.stringify(parts));
}
