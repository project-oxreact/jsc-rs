// SPDX-License-Identifier: BSD-3-Clause
// From this directory run "$NATIVE_JSC" relative_data.js > relative_data.tsv.
// JSCOnly 6468bf53, ICU 78.3, CLDR 48.0. Unicode-3.0, see LICENSE-UNICODE.
// Extract grammatical patterns, sharing the locale set and plural categories
// of number_patterns.js. @ marks a single localized numeric field group.
const locales = new Set(read('number_data.tsv').trim().split('\n').map(s => s.split('\t')[0]));
const ids = {zero:'z',one:'o',two:'t',few:'f',many:'m',other:'x'};
const bases = new Map();
for (const locale of locales) {
    const language = locale.split('-')[0];
    const rules = new Intl.PluralRules(locale);
    const samples = new Map();
    for (const i of [1.5,5,3,2,1,0,11,100,1000000]) {
        const id = ids[rules.select(i)];
        if (!samples.has(id)) samples.set(id,i);
    }
    const rows = [];
    for (const style of ['long','short','narrow']) {
        const always = new Intl.RelativeTimeFormat(locale,{style});
        const auto = new Intl.RelativeTimeFormat(locale,{style,numeric:'auto'});
        for (const unit of ['year','quarter','month','week','day','hour','minute','second']) {
            const patterns = new Map();
            for (const i of [-3,-2,-1,0,1,2,3]) {
                const parts = auto.formatToParts(i,unit);
                if (parts.every(p=>p.type==='literal')) patterns.set(String(i),auto.format(i,unit));
            }
            for (const [id,i] of samples) {
                for (const sign of [-1,1]) {
                    let pattern = '', number = false;
                    for (const part of always.formatToParts(sign*i,unit)) {
                        if (part.type === 'literal') pattern += part.value;
                        else if (!number) { pattern += '@'; number = true; }
                    }
                    patterns.set((sign<0?'-':'+')+id,pattern);
                }
            }
            for (const [key,pattern] of patterns) {
                if (/[\r\n\t]/.test(pattern)) throw Error('invalid separator');
                rows.push([style,unit,key,pattern].join('\t'));
            }
        }
    }
    if (locale === language) bases.set(locale,rows);
    for (const [i,row] of rows.entries()) {
        if (locale === language || row !== bases.get(language)[i]) print(locale+'\t'+row);
    }
}
