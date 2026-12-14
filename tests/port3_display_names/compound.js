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
