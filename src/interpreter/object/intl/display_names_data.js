// SPDX-License-Identifier: BSD-3-Clause
// Regenerate display_names_data.tsv with the pinned C++ JSC shell:
//   $NATIVE_JSC display_names_data.js > display_names_data.tsv
// Records are locale, type, style, code and name. `pattern` records hold the
// text that composes a language with its subtags; the separator is stored
// between {0} and {1} so that no field ends in a space. A short or narrow record,
// or a standard-language record, is omitted when it repeats the long or
// dialect name.
const locales = ["en", "en-US", "en-GB", "de", "de-DE", "es", "es-ES", "fr", "fr-FR", "he", "ja", "ja-JP", "zh", "zh-CN"];
const words = (text) => text.split(" ");
const codes = {
    language: words("af am ar bg bn ca cs da de de-AT de-CH el en en-AU en-CA en-GB en-US es es-419 es-ES es-MX et fa fi fr fr-CA fr-CH he hi hr hu id it ja ko lt lv ms nb nl nl-BE pl pt pt-BR pt-PT ro ru sk sl sr sv sw ta th tr uk und ur vi zh zh-Hans zh-Hant"),
    region: words("001 150 419 AE AR AT AU BE BR CA CH CL CN CO CZ DE DK EG ES FI FR GB GR HK HU ID IE IL IN IR IT JP KR MX NL NO NZ PE PH PK PL PT RO RU SA SE SG TH TR TW UA US VE VN ZA ZZ"),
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
}
for (const locale of locales) {
    composition(locale);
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
