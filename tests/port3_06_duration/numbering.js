// SPDX-License-Identifier: BSD-3-Clause
// A decimal prefix belongs to its numeric field. A clock delimiter has no unit.
for (const [locale, numberingSystem, style, iso] of [
    ["az-u-nu-arab", undefined, "digital", "PT2H3.125S"],
    ["az-AZ", "arabext", "digital", "-PT3.125S"],
    ["az-Latn-u-nu-arab", "roman", "long", "-P12345DT2H"],
    [["zz", "az-Latn-AZ-u-nu-latn"], "arab", "short", "P2DT3S"],
    ["az-u-nu-arab", "latn", "digital", "PT1M"],
    ["az-u-nu-foobar", undefined, "long", "P2D"]
]) {
    const options = {style, numberingSystem};
    const formatter = new Intl.DurationFormat(locale, options);
    const {locale:tag, numberingSystem:nu} = formatter.resolvedOptions();
    const duration = Temporal.Duration.from(iso);
    const parts = formatter.formatToParts(duration);
    const text = formatter.format(duration);
    if (parts.map(p => p.value).join("") !== text) throw Error("parts");
    if (duration.toLocaleString(locale, options) !== text) throw Error("Temporal");
    print(tag, nu, text);
    print(JSON.stringify(parts.map(p => [p.type, p.unit, p.value])));
}
