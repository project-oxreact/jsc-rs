// Run with both shells; the outputs must be equal.
const show = (label, action) => {
    try { print(label, JSON.stringify(action()) ?? "undefined"); }
    catch (e) { print(label, "threw", e.name, e.message); }
};
const make = (locale, options) => new Intl.DisplayNames(locale, options);
const samples = {
    language: ["en", "en-gb", "zh-Hant", "fr-CA", "pt-BR", "xx"],
    region: ["us", "DE", "419", "ZZ", "AA"],
    script: ["latn", "Hans", "Qaaa"],
    currency: ["usd", "EUR", "JPY", "XYZ"],
    calendar: ["gregory", "islamic-civil", "ROC", "abc"],
    dateTimeField: ["era", "weekOfYear", "timeZoneName"],
};
for (const locale of ["en", "en-US", "de", "es", "fr", "he", "ja-JP", "zh-CN"])
    for (const type in samples)
        for (const style of ["long", "short", "narrow"])
            for (const languageDisplay of ["dialect", "standard"])
                show([locale, type, style, languageDisplay].join(), () => {
                    const names = make(locale, { type, style, languageDisplay });
                    return samples[type].map((code) => names.of(code));
                });
show("none", () => make("en", { type: "region", fallback: "none" }).of("AA"));
show("resolved", () => make("de-DE-u-ca-buddhist", { type: "language" }).resolvedOptions());
show("resolved region", () => make(undefined, { type: "region", style: "short" }).resolvedOptions());
show("supported", () => Intl.DisplayNames.supportedLocalesOf(["de-DE", "xx", "en"]));
show("tag", () => Object.prototype.toString.call(make("en", { type: "region" })));
show("shape", () => [Intl.DisplayNames.length, Intl.DisplayNames.name, Object.getPrototypeOf(Intl.DisplayNames) === Function.prototype, Object.getOwnPropertyNames(Intl.DisplayNames.prototype).sort()]);
show("call", () => Intl.DisplayNames("en", { type: "region" }));
show("no options", () => make("en"));
show("primitive options", () => make("en", 1));
show("no type", () => make("en", {}));
for (const key of ["localeMatcher", "style", "type", "fallback", "languageDisplay"])
    show("invalid " + key, () => make("en", { type: "region", [key]: "bad" }));
show("order", () => {
    const log = [];
    const value = (key, text) => ({ toString() { log.push("string " + key); return text; } });
    const options = {};
    for (const [key, text] of [["localeMatcher", "lookup"], ["style", "short"], ["type", "region"], ["fallback", "none"], ["languageDisplay", "standard"]])
        Object.defineProperty(options, key, { get() { log.push("get " + key); return value(key, text); } });
    make("en", options).of({ toString() { log.push("code"); return "fr"; } });
    return log;
});
show("brand before code", () => make("en", { type: "region" }).of.call({}, { toString() { print("converted"); } }));
show("resolvedOptions brand", () => Intl.DisplayNames.prototype.resolvedOptions.call(1));
for (const [type, code] of [["language", "en_US"], ["language", "en-u-ca-roc"], ["region", "a"], ["script", "abc"], ["currency", "ab"], ["calendar", "a_b"], ["dateTimeField", "week"]])
    show("bad " + type + " " + code, () => make("en", { type }).of(code));
// Compound identifiers compose a name; an unnamed subtag must not.
for (const locale of ["en", "en-US", "en-GB", "de", "de-DE", "es", "es-ES", "fr", "fr-FR", "he", "ja", "ja-JP", "zh", "zh-CN"])
    for (const languageDisplay of ["dialect", "standard"])
        for (const style of ["long", "short", "narrow"])
            show(["composed", locale, languageDisplay, style].join(), () => {
                const names = make(locale, { type: "language", languageDisplay, style, fallback: "none" });
                return ["de-Latn-CH", "fr-BE", "zh-Hans-SG", "zh-Hant-TW", "en-Latn-GB", "sr-Cyrl", "pt-Latn-BR", "ja-Jpan", "ru-UA", "es-HK", "xx-US", "en-QZ", "fr-Qaaa", "fr-Latn-QZ"].map((code) => names.of(code));
            });
show("unnamed compound code", () => ["xx-us", "en-qz", "fr-qaaa-be"].map((code) => make("en", { type: "language" }).of(code)));
show("long calendar", () => make("en", { type: "calendar" }).of("ethiopic-amete-alem"));
