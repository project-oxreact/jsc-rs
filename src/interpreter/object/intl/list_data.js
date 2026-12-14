// SPDX-License-Identifier: BSD-3-Clause
// Regenerate here with "$NATIVE_JSC" list_data.js > list_data.tsv.
// WebKit JSCOnly 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b, ICU 78.3,
// CLDR 48.0. The generated strings are Unicode-3.0 data (LICENSE-UNICODE).
const locales = new Set(read('number_data.tsv').trim().split('\n').map(s=>s.split('\t')[0]));
for (const id of ('af am az bg ca cs cy da el et eu fi fil gl hr hu id is ka kk km kn lo lt lv ' +
                  'ml mr ms my nb ne nn pa ro sk sl sq sr sw ta te tr uk ur vi zu ' +
                  'cs-CZ da-DK el-GR fi-FI id-ID nb-NO tr-TR uk-UA zh-HK es-AR es-419 en-NZ en-ZA').split(' '))
    locales.add(id);

// CLDR pair, start, middle, end and contextual pair/end separators.
// Check that all fields are in order and there are no unrepresented affixes.
function separators(f, items) {
    const parts=f.formatToParts(items);
    const result=[];
    let n=0;
    for (const part of parts) {
        if(part.type==='element') {
            if (part.value!==items[n++]) throw new Error('unexpected element');
            if (n<items.length) result.push('');
        } else {
            if (!n || n===items.length || part.type!=='literal') throw new Error('unexpected affix');
            result[n-1]+=part.value;
        }
    }
    if(n!==items.length) throw new Error('missing element');
    return result;
}
for (const locale of locales) {
    for(const type of ['conjunction','disjunction','unit']) {
        for(const style of ['long','short','narrow']) {
            const f=new Intl.ListFormat(locale,{type,style});
            if(f.resolvedOptions().locale!==locale) throw new Error('Unexpected fallback '+locale);
            const last=locale.startsWith('he')?'אב':type==='disjunction'?'o':'i';
            const fields = [...separators(f,['x','z']), ...separators(f,['x','y','w','z']),
                ...separators(f,['x',last]), separators(f,['x','y',last])[1]];
            if(fields.some(s=>/[\t\r\n]/.test(s))) throw new Error('invalid field');
            print([locale,type,style,...fields,'.'].join('\t'));
        }
    }
}
