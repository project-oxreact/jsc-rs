// SPDX-License-Identifier: BSD-3-Clause
// Regenerate in this directory: "$NATIVE_JSC" number_data.js > number_data.tsv
// WebKit JSCOnly 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b, Linux x86-64,
// system ICU 78.3 (Unicode 17.0, CLDR 48.0, tz 2026a), default en-US/latn.
// The generated values are ICU data under Unicode-3.0 (see LICENSE-UNICODE,
// from /usr/share/licenses/icu/LICENSE). Encode code points as hex, including
// directional marks and spaces. The first row for each locale is its default.
const locales = ('en en-US en-GB en-CA en-AU en-IN de de-DE de-AT de-CH fr fr-FR fr-CA fr-CH ' +
    'es es-ES es-MX it it-IT pt pt-BR pt-PT nl nl-NL ru ru-RU pl pl-PL sv sv-SE ' +
    'hi hi-IN bn bn-BD bn-IN ar ar-EG ar-SA fa fa-IR he he-IL zh zh-CN zh-TW zh-Hans zh-Hant ' +
    'ja ja-JP ko ko-KR th th-TH').split(' ');
function encode(value) {
    return Array.from(value, c => c.codePointAt(0).toString(16)).join(',');
}
// Reuse the complete digit repertoire already in DurationFormat. Reject
// omitted symbol rows unless only the ten decimal digits differ from latn.
const digits = new Map(read("duration/data.tsv").split("\n")
    .filter(line => line.startsWith("digits\t"))
    .map(line => line.split("\t").slice(1)));
for (const locale of locales) {
    const defaults = new Intl.NumberFormat(locale).resolvedOptions();
    if (defaults.locale !== locale) throw new Error("Unexpected locale fallback for " + locale);
    const systems = new Set([defaults.numberingSystem, 'latn', 'arab', 'arabext']);
    if (/^(en|hi|th|bn|fa|ar)/.test(locale))
        for (const id of ['deva', 'thai', 'beng', 'fullwide']) systems.add(id);
    let latin;
    for (const numberingSystem of new Set([...systems,...Intl.supportedValuesOf("numberingSystem")])) {
        const make = options => new Intl.NumberFormat(locale, { numberingSystem, ...options });
        const format = make({});
        if (format.resolvedOptions().numberingSystem !== numberingSystem)
            throw new Error("Unsupported numbering system " + locale + "/" + numberingSystem);
        const sample = format.formatToParts(-123456789.5);
        const get = (key, parts = sample) => parts.find(p => p.type === key)?.value ?? '';
        const positive = make({signDisplay:'always'}).formatToParts(1);
        const percentFormat = make({style:'percent'});
        const percent = percentFormat.formatToParts(1234567.89);
        const sci = make({notation:'scientific'}).formatToParts(.01);
        function literals(parts, type) {
            const i = parts.findIndex(p => p.type === type);
            if (i < 0) throw new Error("Missing " + type);
            return [parts[i-1], parts[i+1]].map(p => p?.type === 'literal' ? p.value : '');
        }
        const values = [
            get('decimal'), get('group'), get('minusSign'), get('plusSign', positive),
            get('percentSign', percent), format.format(NaN), format.format(Infinity),
            get('exponentSeparator', sci), get('exponentMinusSign', sci),
            make({useGrouping:false, minimumIntegerDigits:10}).format(123456789),
            ...literals(sample, 'minusSign'), ...literals(positive, 'plusSign'),
            ...literals(percent, 'percentSign'),
            ...literals(sci, 'exponentMinusSign'),
            get('approximatelySign', format.formatRangeToParts(1, 1)),
            get('literal', format.formatRangeToParts(1, 2))
        ];
        // Decimal and percent patterns may use different grouping (e.g. bn).
        const grouping = (parts, four) => [
            Array.from(parts.filter(p => p.type === 'integer').at(-2).value).length,
            +four.some(p => p.type === 'group')
        ];
        const groups = [...grouping(sample, format.formatToParts(1234)),
            ...grouping(percent, percentFormat.formatToParts(12.34))];
        if (values[9] !== digits.get(numberingSystem)) throw new Error("Digit mismatch " + numberingSystem);
        const fields = JSON.stringify([...groups,...values.filter((_,i)=>i!==9)]);
        if (numberingSystem === "latn") latin = fields;
        if (systems.has(numberingSystem))
            print([locale, numberingSystem, ...groups, ...values.map(encode)].join('\t') + '\t.');
        else if (fields !== latin)
            throw new Error("Missing symbols " + locale + "/" + numberingSystem);
    }
}
