// Region, script, currency and calendar codes, invalid codes and getter order,
// run with both shells; the outputs must be equal.
const show = (label, action) => {
    try { print(label, JSON.stringify(action()) ?? "undefined"); }
    catch (e) { print(label, "threw", e.name, e.message); }
};
const make = (locale, options) => new Intl.DisplayNames(locale, options);
const attempt = (action) => {
    try { return action() ?? "(undefined)"; } catch (e) { return e.name + ": " + e.message; }
};
const samples = {
    region: ["ke", "Ax", "su", "bu", "830", "QZ", "999"],
    script: ["adlm", "BENG", "geor", "kHMR", "Mymr", "Tibt", "Cans", "Zsye", "Qaaa", "Qabx", "Zzzz", "Aaaa"],
    currency: ["chf", "Inr", "XAU", "qqq", "usd", "AFN", "BDT", "BYN", "CAD", "CNY", "EUR", "GBP", "JPY", "KZT", "PHP", "RUB", "SYP", "UAH", "VND", "ZWL",
        "ADP", "BEF", "XBT", "XTS", "XXX", "XUA", "ZZZ", "AAA"],
    calendar: ["gregory", "GREGORY", "gregorian", "ethioaa", "ethiopic-amete-alem", "islamicc", "islamic-civil", "ISO8601", "roc", "abc", "Abc-DEF"],
};
for (const locale of ["en", "en-US", "en-GB", "de", "de-DE", "es", "es-ES", "fr", "fr-FR", "he", "ja", "ja-JP", "zh", "zh-CN"])
    for (const type in samples)
        for (const style of ["long", "short", "narrow"])
            for (const fallback of ["code", "none"])
                show([locale, type, style, fallback].join(), () => {
                    const names = make(locale, { type, style, fallback });
                    return samples[type].map((code) => attempt(() => names.of(code)));
                });
// A script outside the pattern's own examples composes like any other.
for (const locale of ["en", "de", "es", "fr", "he", "ja", "zh"])
    show("compound script " + locale, () => ["ko-Adlm", "ko-Geor-KE", "sv-Tibt", "uk-Zsye", "tr-Qaaa"].map((code) => make(locale, { type: "language" }).of(code)));
const invalid = {
    region: ["", "A", "ABC", "12", "1234", "U1", "U-S", "US ", "ÜS"],
    script: ["", "Lat", "Latin", "L4tn", "Latn ", "La-tn"],
    currency: ["", "US", "USDD", "U1D", "US ", "ÜSD"],
    calendar: ["", "ab", "abcdefghi", "a_b", "abc-", "-abc", "abc--def", "abc def"],
};
for (const type in invalid)
    for (const code of invalid[type])
        show("invalid " + type + " " + JSON.stringify(code), () => make("en", { type }).of(code));
for (const code of [undefined, null, 1, 419, true, {}, Symbol("x"), ["de"]])
    show("coerce " + typeof code, () => make("en", { type: "region" }).of(code));
for (const type of ["region", "script", "currency", "calendar"])
    show("order " + type, () => {
        const log = [];
        const values = { localeMatcher: "lookup", style: "short", type, fallback: "none", languageDisplay: "standard" };
        const options = {};
        for (const key in values)
            Object.defineProperty(options, key, { get() {
                log.push("get " + key);
                return { toString() { log.push("string " + key); return values[key]; } };
            } });
        const locales = { get length() { log.push("length"); return 1; }, get 0() { log.push("locale"); return "de"; } };
        const target = new Proxy(Intl.DisplayNames, { get(t, key) { log.push("target " + String(key)); return t[key]; } });
        const names = new target(locales, options);
        attempt(() => names.of({ toString() { log.push("code"); return "??"; } }));
        return [log, names.resolvedOptions()];
    });
for (const stop of ["localeMatcher", "style", "type", "fallback", "languageDisplay"])
    for (const bad of [false, true])
        show((bad ? "bad " : "throwing ") + stop, () => {
            const log = [];
            const options = {};
            for (const key of ["localeMatcher", "style", "type", "fallback", "languageDisplay"])
                Object.defineProperty(options, key, { get() {
                    log.push(key);
                    if (key === stop && !bad) throw new Error("stop");
                    return key === stop ? "bad" : key === "type" ? "script" : undefined;
                } });
            try { make("en", options); } catch (e) { return [log, e.name, e.message]; }
            return log;
        });
show("brand before code", () => {
    const log = [];
    const of = make("en", { type: "script" }).of;
    return [attempt(() => of.call({}, { toString() { log.push("code"); return "Latn"; } })), log];
});
