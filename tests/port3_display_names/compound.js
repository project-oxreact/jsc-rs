// Compound language identifiers, run with both shells; the outputs must be equal.
const show = (label, action) => {
    try { print(label, JSON.stringify(action()) ?? "undefined"); }
    catch (e) { print(label, "threw", e.name, e.message); }
};
const make = (locale, options) => new Intl.DisplayNames(locale, options);
// Compound identifiers compose a name; an unnamed subtag must not.
for (const locale of ["en", "en-US", "en-GB", "de", "de-DE", "es", "es-ES", "fr", "fr-FR", "he", "ja", "ja-JP", "zh", "zh-CN"])
    for (const languageDisplay of ["dialect", "standard"])
        for (const style of ["long", "short", "narrow"])
            show(["composed", locale, languageDisplay, style].join(), () => {
                const names = make(locale, { type: "language", languageDisplay, style, fallback: "none" });
                return ["de-Latn-CH", "fr-BE", "zh-Hans-SG", "zh-Hant-TW", "en-Latn-GB", "sr-Cyrl", "pt-Latn-BR", "ja-Jpan", "ru-UA", "es-HK", "xx-US", "en-QZ", "fr-Qaaa", "fr-Latn-QZ"].map((code) => names.of(code));
            });
show("unnamed compound code", () => ["xx-us", "en-qz", "fr-qaaa-be"].map((code) => make("en", { type: "language" }).of(code)));
for (const code of ["de-Latn-CH", "fr-BE", "zh-Hant-TW", "en-GB", "es-419", "zh-CN", "iw", "mo"])
    show("example " + code, () => ["en", "de", "ja-JP", "zh-CN", "he", "fr"].map((locale) => make(locale, { type: "language" }).of(code)));
for (const code of ["", "en_US", "en-u-ca-roc", "en-x-y", "abcd", "root"])
    show("rejected " + JSON.stringify(code), () => make("en", { type: "language", fallback: "none" }).of(code));
// Dialect substitution, variants and ICU aliases, in every recorded locale.
for (const locale of ["en", "en-US", "en-GB", "de", "de-DE", "es", "es-ES", "fr", "fr-FR", "he", "ja", "ja-JP", "zh", "zh-CN"])
    for (const languageDisplay of ["dialect", "standard"])
        for (const style of ["long", "short", "narrow"])
            show(["dialect", locale, languageDisplay, style].join(), () => {
                const names = make(locale, { type: "language", languageDisplay, style });
                return ["ar-001", "hi-Latn", "hi-Latn-IN", "ro-MD", "sw-CD", "fa-AF", "de-1901", "de-CH-1901", "nl-BE-1901", "en-US-posix", "ca-valencia", "ca-ES-valencia", "es-419-valencia",
                    "cmn", "cmn-Hans", "cmn-TW", "arb", "chi", "swh", "zsm-SG", "rum-MD", "fil", "tl", "no", "sh", "yue-HK", "uz-Arab-AF", "sr-Cyrl-RS", "en-AQ", "de-MM", "cmn-QZ", "de-1901-QZ", "zz-1901", "en-posix", "zz-posix", "en-posix-1901", "de-1901-1996", "es-419-1901", "pt-PT-1901"].map((code) => {
                    try { return names.of(code); } catch (e) { return code + " " + e.name; }
                });
            });
// Script, region and dialect fallback for further languages. An unnamed
// subtag gives the whole code, or undefined, never a partial name.
const further = [];
for (const language of ["ko", "sv", "tr", "uk", "sw"]) {
    for (const script of ["", "-Latn", "-Hant", "-Qaaa"])
        for (const region of ["", "-KE", "-AX", "-419", "-SU", "-BU", "-QZ"])
            further.push(language + script + region);
    further.push(language + "-1901", language + "-KE-1901", language + "-zzzzz", language.toUpperCase() + "-latn-ke");
}
further.push("sr-ME", "sw-CD", "sw-ZR", "ro-MD", "mo-MD");
for (const locale of ["en", "en-US", "en-GB", "de", "de-DE", "es", "es-ES", "fr", "fr-FR", "he", "ja", "ja-JP", "zh", "zh-CN"])
    for (const languageDisplay of ["dialect", "standard"])
        for (const style of ["long", "short", "narrow"])
            for (const fallback of ["code", "none"])
                show(["further", locale, languageDisplay, style, fallback].join(), () => {
                    const names = make(locale, { type: "language", languageDisplay, style, fallback });
                    return further.map((code) => names.of(code) ?? "(undefined)");
                });
for (const fallback of ["code", "none"])
    show("further regions " + fallback, () => ["en", "de", "es", "fr", "he", "ja", "zh"].map((locale) =>
        ["KE", "AX", "BY", "SU", "DD", "BU", "ZR", "150", "830", "QZ", "999"].map((code) =>
            make(locale, { type: "region", fallback }).of(code) ?? "(undefined)")));
