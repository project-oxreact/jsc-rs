// SPDX-License-Identifier: BSD-3-Clause
// Derive symbols from actual date fields. The numbering system can change
// the separator before a fraction independently of date punctuation.
for (const numberingSystem of Intl.supportedValuesOf("numberingSystem")) {
    const digits = new Intl.NumberFormat("en", {
        numberingSystem, useGrouping:false, minimumIntegerDigits:10
    }).format(123456789);
    const glyphs = [...digits];
    if (new Set(glyphs).size !== 10 || glyphs.length !== 10) throw Error(numberingSystem);
    const separators = ids.map(id => {
        const f = new Intl.DateTimeFormat(id, {
            numberingSystem, timeZone:"UTC", second:"numeric", fractionalSecondDigits:3
        });
        const [second, point, fraction] = f.formatToParts(1234);
        if (f.resolvedOptions().numberingSystem !== numberingSystem ||
            second.value !== glyphs[1] || point.type !== "literal" ||
            fraction.value !== glyphs.slice(2,5).join("")) throw Error(id+" "+numberingSystem);
        return point.value;
    });
    print([numberingSystem, digits, ...separators].join("\t"));
}
