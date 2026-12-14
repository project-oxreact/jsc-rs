// SPDX-License-Identifier: BSD-3-Clause
// An implicitly selected calendar and the same explicit keyword can use
// different ICU skeletons. Repeat the implicit call after the explicit one.
for (const [locale, calendar] of [
    ["uz-AF"], ["uz-AF","persian"], ["uz-AF-u-ca-persian"], ["uz-AF"],
    ["uz-Arab-AF-u-nu-arabext"], ["uz-AF","foobar"], ["fa-IR"], ["th-TH"],
    ["ja-JP-u-ca-japanese"], ["fr-FR","islamicc"], ["de-DE","islamic"],
    ["en-US","ethiopic-amete-alem"], ["en-GB-u-ca-iso8601"]
]) {
    const f = new Intl.DateTimeFormat(locale, {timeZone:"UTC", calendar});
    const r = f.resolvedOptions();
    print(r.locale, r.calendar, r.numberingSystem, JSON.stringify(f.formatToParts(0)));
}
