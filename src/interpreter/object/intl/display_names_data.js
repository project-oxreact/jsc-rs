// SPDX-License-Identifier: BSD-3-Clause
// Regenerate display_names_data.tsv with the pinned C++ JSC shell:
//   $NATIVE_JSC display_names_data.js > display_names_data.tsv
// Records are locale, type, style, code and name. `pattern` records hold the
// text that composes a language with its subtags; the separator is stored
// between {0} and {1} so that no field ends in a space. `variant` records name
// variants, and `alias` records the languages ICU names as another. Compound
// identifiers with a name of their own are found here, not listed. A short or
// narrow record,
// or a standard-language record, is omitted when it repeats the long or
// dialect name.
const locales = ["en", "en-US", "en-GB", "de", "de-DE", "es", "es-ES", "fr", "fr-FR", "he", "ja", "ja-JP", "zh", "zh-CN"];
const words = (text) => text.split(" ");
const codes = {
    language: words("af am ar bg bn ca cs da de de-AT de-CH el en fil no sh tl uz yue en-AU en-CA en-GB en-US es es-419 es-ES es-MX et fa fi fr fr-CA fr-CH he hi hr hu id it ja ko lt lv ms nb nl nl-BE pl pt pt-BR pt-PT ro ru sk sl sr sv sw ta th tr uk und ur vi zh zh-Hans zh-Hant"),
    region: words("001 150 419 AF AQ CD MD MM RS AE AR AT AU BE BR CA CH CL CN CO CZ DE DK EG ES FI FR GB GR HK HU ID IE IL IN IR IT JP KR MX NL NO NZ PE PH PK PL PT RO RU SA SE SG TH TR TW UA US VE VN ZA ZZ"),
    script: words("Arab Armn Beng Cyrl Deva Grek Hang Hans Hant Hebr Hira Jpan Kana Kore Latn Taml Thai Zyyy Zzzz"),
    currency: words("AED ARS AUD BRL CAD CHF CNY CZK DKK EUR GBP HKD HUF IDR ILS INR JPY KRW MXN NOK NZD PLN RUB SEK SGD THB TRY TWD USD XXX ZAR"),
    calendar: words("buddhist chinese coptic dangi ethioaa ethiopic gregory hebrew indian islamic islamic-civil islamic-rgsa islamic-tbla islamic-umalqura iso8601 japanese persian roc"),
    dateTimeField: words("era year quarter month weekOfYear weekday day dayPeriod hour minute second timeZoneName"),
};
function composition(locale) {
    const of = (type, style, code) => new Intl.DisplayNames(locale, { type, style, fallback: "none" }).of(code);
    const french = of("language", "long", "fr");
    const belgium = of("region", "long", "BE");
    const latin = of("script", "long", "Latn");
    const pattern = of("language", "long", "fr-BE").replace(french, "{0}").replace(belgium, "{1}");
    const both = of("language", "long", "fr-Latn-BE");
    const separator = both.slice(both.indexOf(latin) + latin.length, both.lastIndexOf(belgium));
    print([locale, "pattern", "long", "name", pattern].join("\t"));
    print([locale, "pattern", "long", "separator", `{0}${separator}{1}`].join("\t"));
    const [head, tail] = pattern.replace("{0}", french).split("{1}");
    for (const variant of words("1901 1996 fonipa oxendict posix valencia")) {
        const composed = of("language", "long", "fr-" + variant);
        if (composed?.startsWith(head) && composed.endsWith(tail))
            print([locale, "variant", "long", variant, composed.slice(head.length, composed.length - tail.length)].join("\t"));
    }
    composition.patterns.set(locale, pattern);
    return pattern;
}
composition.patterns = new Map();
// A compound belongs in the language table when any locale does not compose it.
function findOwnNames() {
    const found = new Set();
    const languages = codes.language.filter((code) => !code.includes("-"));
    for (const locale of locales) {
        const pattern = composition(locale);
        for (const style of ["long", "short"]) {
            const names = (type) => new Intl.DisplayNames(locale, { type, style, fallback: "none" });
            const language = names("language");
            for (const [type, parts] of [["region", codes.region], ["script", codes.script]]) {
                const part = names(type);
                const partNames = parts.map((code) => part.of(code)?.replaceAll("(", "[").replaceAll(")", "]").replaceAll("（", "［").replaceAll("）", "］"));
                for (const base of languages) {
                    const baseName = language.of(base);
                    parts.forEach((code, i) => {
                        const own = language.of(base + "-" + code);
                        if (own !== undefined && own !== pattern.replace("{0}", baseName).replace("{1}", partNames[i]))
                            found.add(base + "-" + code);
                    });
                }
            }
        }
    }
    codes.language = [...new Set([...codes.language, ...found])];
}
// Before a variant ICU takes a pair's own entry as the base, and composes the
// pair otherwise, even where both read the same. `substitute` records which.
function substitutes(locale) {
    const pattern = composition.patterns.get(locale);
    for (const pair of codes.language.filter((code) => code.includes("-"))) {
        let long = false;
        for (const style of ["long", "short", "narrow"]) {
            const of = (code) => new Intl.DisplayNames(locale, { type: "language", style, fallback: "none" }).of(code);
            const [head, tail] = pattern.replace("{0}", of("fr")).split("{1}");
            const variant = of("fr-1901").slice(head.length, -tail.length);
            const used = of(pair + "-1901") === pattern.replace("{0}", of(pair)).replace("{1}", variant);
            if (used !== long)
                print([locale, "substitute", style, pair, used ? "1" : "0"].join("\t"));
            if (style === "long")
                long = used;
        }
    }
}
function aliases() {
    const english = new Intl.DisplayNames("en", { type: "language", fallback: "none" });
    const japanese = new Intl.DisplayNames("ja", { type: "language", fallback: "none" });
    const known = new Map(codes.language.map((code) => [english.of(code), code]));
    const letters = [..."abcdefghijklmnopqrstuvwxyz"];
    for (const a of letters)
        for (const b of letters)
            for (const c of ["", ...letters]) {
                const code = a + b + c;
                const name = english.of(code);
                const target = name === undefined ? undefined : known.get(name);
                if (target && target !== code && !target.includes("-") && Intl.getCanonicalLocales(code)[0] === code
                    && japanese.of(code) === japanese.of(target) && english.of(code + "-TW") === english.of(target + "-TW"))
                    print(["en", "alias", "long", code, target].join("\t"));
            }
}
findOwnNames();
aliases();
for (const locale of locales) {
    substitutes(locale);
    for (const type in codes) {
        const names = (style, languageDisplay) => {
            const display = new Intl.DisplayNames(locale, { type, style, languageDisplay, fallback: "none" });
            return codes[type].map((code) => display.of(code));
        };
        const long = names("long", "dialect");
        const variants = [[type, "long", "dialect", long], [type, "short", "dialect", names("short", "dialect")], [type, "narrow", "dialect", names("narrow", "dialect")]];
        if (type === "language") {
            for (const style of ["long", "short", "narrow"])
                variants.push(["language-standard", style, "standard", names(style, "standard")]);
        }
        for (const [table, style, languageDisplay, values] of variants) {
            const base = table === "language-standard" ? names(style, "dialect") : style === "long" ? null : long;
            codes[type].forEach((code, i) => {
                if (values[i] !== undefined && (!base || base[i] !== values[i]))
                    print([locale, table, style, code, values[i]].join("\t"));
            });
        }
    }
}
