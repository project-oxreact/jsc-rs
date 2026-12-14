// SPDX-License-Identifier: BSD-3-Clause
// Run here with "$NATIVE_JSC" number_patterns.js > number_patterns.tsv.
// WebKit JSCOnly 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b, ICU 78.3,
// CLDR 48.0. Generated data is covered by Unicode-3.0 (LICENSE-UNICODE).
// Extract typed affixes, never the sample numbers. Regional overrides inherit
// from the language only when the complete generated record is identical.
const locales = new Set(read('number_data.tsv').trim().split('\n').map(s => s.split('\t')[0]));
const currencies = ['ZZZ', ...Intl.supportedValuesOf('currency')];
const units = [...Intl.supportedValuesOf('unit'),
    'kilometer-per-hour', 'meter-per-second', 'mile-per-hour', 'mile-per-gallon',
    'liter-per-kilometer', 'kilometer-per-liter',
    'kilobyte-per-second', 'megabyte-per-second', 'gigabit-per-second',
    'foot-per-second', 'meter-per-hour', 'gram-per-liter'];
const kinds = {literal:'l', currency:'c', unit:'u', compact:'k'};
function pattern(parts, code) {
    const tokens = [];
    for (const {type,value} of parts) {
        if (type === 'integer' || type === 'infinity') tokens.push('#');
        else if(type==='minusSign') tokens.push('-');
        else if(type==='plusSign') tokens.push('+');
        else if (type in kinds) {
            if (/[|;\t\n]/.test(value)) throw new Error('Invalid pattern token');
            tokens.push(type === 'currency' && value === code ? '@' : kinds[type] + value);
        } else if (type !== 'decimal' && type !== 'fraction') throw new Error(type);
    }
    return tokens.join('|');
}
const ids = {zero:'z',one:'o',two:'t',few:'f',many:'m',other:'x'};
// Intern currency layouts separately from the labels. Currency spacing
// depends on whether the adjoining field is a digit or a nonfinite symbol.
const layouts = new Map();
function currencyPattern(make, options, symbol) {
    const label=symbol.formatToParts(2).find(p=>p.type==='currency').value;
    const variants=[];
    for(const currencySign of ['standard','accounting']){
        const plain=currencySign==='standard'?symbol:make({...options,currencySign});
        const signed=make({...options,currencySign,signDisplay:'always'});
        for (const value of [2, Infinity]) {
            variants.push(pattern(plain.formatToParts(value),label),
                pattern(plain.formatToParts(-value),label),pattern(signed.formatToParts(value),label));
        }
    }
    const layout=variants.join(';');
    if(!layouts.has(layout)){
        const id='layout/'+layouts.size;
        layouts.set(layout,id);
        print(['*',id,escapeSpaces(layout)].join('\t'));
    }
    return layouts.get(layout)+'|'+(label===options.currency?'@':label);
}
function escapeSpaces(value) {
    return value.replace(/[\s\u061c\u200e\u200f]/g, c=>'\\'+c.charCodeAt(0).toString(16).padStart(4,'0'));
}
const bases = new Map();
for (const locale of locales) {
    gc(); // Release native ICU formatter caches between locale batches.
    const language = locale.split('-')[0];
    const records = new Map();
    const make = options => new Intl.NumberFormat(locale,{useGrouping:false,...options});
    const plural = new Intl.PluralRules(locale);
    const visible = new Intl.PluralRules(locale,{minimumFractionDigits:1});
    const rule = (n, p=plural) => ids[p.select(n)];
    // Distinguish exact small integers from the repeating final two digits,
    // visible trailing zeros, and fractional coefficients.
    const integers = Array.from({length:200},(_,i)=>i);
    records.set('plural', [integers.map(i=>rule(i)).join(''),
        integers.map(i=>rule(i,visible)).join(''),integers.map(i=>rule(i+.5)).join('')].join('/'));
    const samples = new Map();
    for (const i of [1.5, 5, 3, 2, 1, 0, 11, 100])
        if (!samples.has(rule(i))) samples.set(rule(i),i);
    function forms(f,code) {
        const entries = [];
        for (const [id,i] of samples)
            entries.push([id,pattern(f.formatToParts(i),code)]);
        return variants(entries);
    }
    function variants(entries) {
        const fallback = (entries.find(([id])=>id==='x') || entries[0])[1];
        return [fallback, ...entries.filter(([,p])=>p!==fallback).map(([id,p])=>id+p)].join(';');
    }
    for (const currencySign of ['standard','accounting']) {
        const f=new Intl.NumberFormat(locale,{style:'currency',currency:'USD',currencySign});
        const parts=f.formatToParts(123456789.50);
        records.set(currencySign,[parts.filter(p=>p.type==='integer').at(-2).value.length,
            +f.formatToParts(1234).some(p=>p.type==='group'),
            parts.find(p=>p.type==='group').value,parts.find(p=>p.type==='decimal').value].join('|'));
    }
    for (const code of currencies) {
        const options = {style:'currency', currency:code};
        const symbol=make(options);
        if (locale==='en') {
            const digits=symbol.resolvedOptions().maximumFractionDigits;
            if (digits!==2) print(['*',code,digits].join('\t'));
        }
        const normal=currencyPattern(make,options,symbol);
        const narrowOptions={...options,currencyDisplay:'narrowSymbol'};
        const narrow=currencyPattern(make,narrowOptions,make(narrowOptions));
        const name = forms(make({...options,currencyDisplay:'name',minimumFractionDigits:0,maximumFractionDigits:2}),code);
        records.set('s/'+code,normal);
        records.set('n/'+code,narrow);
        records.set('a/'+code,name);
    }
    for (const unit of units) {
        for (const unitDisplay of ['short','narrow','long'])
            records.set(unitDisplay+'/'+unit,forms(make({style:'unit',unit,unitDisplay})));
    }
    for (const compactDisplay of ['short','long']) {
        const f=make({notation:'compact',compactDisplay});
        const scales=[];
        for(let e=3;e<=16;e++){
            const scale=10**e;
            const parts=f.formatToParts(2*scale);
            if (!parts.some(p=>p.type==='compact') ||
                !parts.some(p=>p.type==='integer' && p.value.length===1)) continue;
            scales.push(e);
            const entries=new Map();
            for(const i of [1.2,2,3,5,1,11]) {
                if(i>=10 && f.formatToParts(10*scale).some(p=>p.type==='integer' && p.value.length===1)) continue;
                const id=rule(i), value=pattern(f.formatToParts(i*scale));
                if(!entries.has(id)) entries.set(id,value);
                else if(i===1 && entries.get(id)!==value) entries.set('1',value);
            }
            // ICU can select a different plural pattern when the rounded
            // coefficient has multiple integer digits at the same scale.
            const wide = new Map();
            for(const i of [10,11,12,13,15,21,22,23,25,100]) {
                const parts=f.formatToParts(i*scale);
                if(!parts.some(p=>p.type==='integer' && p.value.length===String(i).length)) continue;
                const id=rule(i), value=pattern(parts);
                if(!wide.has(id)) wide.set(id,value);
            }
            const base=variants([...entries]);
            let forms=base;
            if(wide.size && variants([...wide])!==base) forms+='~'+variants([...wide]);
            records.set(compactDisplay+'/'+e, forms);
        }
        records.set(compactDisplay,scales.join(','));
    }
    const parent=bases.get(language);
    if (!parent) bases.set(language,records);
    for(const [key,value] of records){
        if(parent && parent.get(key)===value) continue;
        if(!parent && /^[sna]\//.test(key) && !key.endsWith('/ZZZ') &&
            value===records.get(key[0]+'/ZZZ')) continue;
        // Escape spaces and bidi marks to keep whitespace visible in reviews.
        print([locale,key,escapeSpaces(value)].join('\t'));
    }
}
