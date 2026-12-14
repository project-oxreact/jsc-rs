// SPDX-License-Identifier: BSD-3-Clause
// Preserve sign literals and their associated unit on a negative zero hour.
for (const [locale, numberingSystem] of [
    ["fa"], ["fa-IR"], ["fa-u-nu-latn"], ["fa-u-nu-arab"],
    ["fa-u-nu-arab", "arabext"], ["en-u-nu-arabext"], ["ar-EG"]
]) {
    const options = {style:"digital", fractionalDigits:3, numberingSystem};
    const f = new Intl.DurationFormat(locale, options);
    const {locale:tag, numberingSystem:nu} = f.resolvedOptions();
    const d = {seconds:-1, milliseconds:-125};
    const sign = f.formatToParts(d).filter(p => p.unit === "hour" && p.type !== "integer");
    print(tag, nu, f.format(d), JSON.stringify(sign.map(p => [p.type, p.value.codePointAt(0)])));
}
for (const locale of [
    ["zz","ga","fr"], "sr-Latn", "sw-KE", "is-IS", "pt-AO", "cy-GB",
    "zh-Hant-TW", "yue-HK", "en-IN", "tok", "fa-AF", ["zz","zxx"]
]) {
    const f = new Intl.DurationFormat(locale, {style:"long"});
    print(Intl.DurationFormat.supportedLocalesOf(locale).join(","), f.resolvedOptions().locale,
          f.format({days:-1234567, hours:-2, seconds:-1}));
}
