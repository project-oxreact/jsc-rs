// SPDX-License-Identifier: BSD-3-Clause
// From src/interpreter/object/intl:
// "$NATIVE_JSC_BIN" duration/generate.js > duration/data.tsv
// Unicode-3.0 (LICENSE-UNICODE), ICU 78.3 / CLDR 48, JSCOnly 6468bf53e0a3.
// Use the pinned ICU locale inventory, retaining script and region overrides.
// Deduplicate by the complete generated record, never by language alone.
const locales = read("../../../intl/services/locales.tsv").trim().split("\n").map(row => row.split("\t")[0]);
const systems = Intl.supportedValuesOf("numberingSystem");
const units = ["year","month","week","day","hour","minute","second","millisecond","microsecond","nanosecond"];
const styles = ["long","short","narrow"];
const categories = {zero:"z",one:"o",two:"t",few:"f",many:"m",other:"x"};
const tables = new Map();
function row(...fields) {
    if (fields.some(s => /[\t\n\r]/.test(s))) throw Error("Invalid field");
    print(fields.join("\t"));
}
function intern(table, value) {
    if (!tables.has(table)) tables.set(table,new Map());
    const ids = tables.get(table);
    if (!ids.has(value)) {
        row(table,ids.size,value);
        ids.set(value,ids.size);
    }
    return ids.get(value);
}
const hex = text => Array.from(text,c=>c.codePointAt(0).toString(16)).join(",");
for (const numberingSystem of systems) {
    const f = new Intl.NumberFormat("en",{numberingSystem,useGrouping:false,minimumIntegerDigits:10});
    const digits = f.format(123456789);
    if ([...digits].length !== 10) throw Error(numberingSystem);
    row("digits",numberingSystem,digits);
}

// Separate directional literals from the sign itself. A numbering-system
// extension can change both, even when the locale is unchanged.
function symbols(locale,numberingSystem) {
    const nf = new Intl.NumberFormat(locale,{numberingSystem});
    const parts = nf.formatToParts(-12345678.5);
    const sign = parts.findIndex(p=>p.type==="minusSign");
    if (sign < 0) throw Error(locale);
    const literal = i => parts[i]?.type==="literal" ? parts[i].value : "";
    const group = parts.find(p=>p.type==="group")?.value ?? "";
    const integers = parts.filter(p=>p.type==="integer");
    const primary = group ? Array.from(integers.at(-1).value).length : 3;
    const width = Array.from(integers.at(-2)?.value ?? "000").length;
    const unsigned = nf.formatToParts(1234);
    const four = unsigned.some(p=>p.type==="group");
    const clock = new Intl.DurationFormat(locale,{style:"digital",numberingSystem});
    // Number literals are unit-tagged. Only an untagged literal separates
    // the clock fields, even when a decimal prefix precedes every number.
    const separator = clock.formatToParts({hours:1}).find(p=>p.type==="literal" && !p.unit).value;
    const strings = [parts.find(p=>p.type==="decimal").value,group,literal(sign-1),
                     parts[sign].value,literal(sign+1),separator];
    if (unsigned[0].type==="literal") strings.push(unsigned[0].value);
    return intern("symbols",[primary,width,+four,...strings.map(hex)].join("|"));
}

function list(locale,style) {
    const f = new Intl.ListFormat(locale,{style,type:"unit"});
    function gaps(items) {
        const values = Array(items.length-1).fill("");
        let i=0;
        for (const part of f.formatToParts(items)) {
            if (part.type==="element") {
                if (items[i++]!==part.value) throw Error(locale);
            } else if (i && i<items.length) values[i-1]+=part.value;
            else throw Error("unexpected list affix "+locale);
        }
        return values;
    }
    return intern("list",[...gaps(["a","b"]), ...gaps(["a","b","c","d"])].map(hex).join("|"));
}
function pattern(parts) {
    const tokens=[];
    for (const {type,value} of parts) {
        if (type==="integer") tokens.push("#");
        else if(type==="unit" || type==="literal") {
            if (/[|;\\]/.test(value)) throw Error(value);
            tokens.push(type[0]+value);
        } else if (type!=="decimal" && type!=="fraction") throw Error(type);
    }
    return tokens.join("|").replace(/[\s\u061c\u200e\u200f]/g,c=>"\\"+c.charCodeAt(0).toString(16).padStart(4,"0"));
}
function unitForms(locale) {
    const rules = new Intl.PluralRules(locale);
    const visible = new Intl.PluralRules(locale,{minimumFractionDigits:1});
    const ints = Array.from({length:200},(_,i)=>i);
    const select = n=>categories[rules.select(n)];
    const plural = intern("plural",[ints.map(select),ints.map(i=>categories[visible.select(i)]),
        ints.map(i=>select(i+.5))].map(v=>v.join("")).join("/"));
    const sample = new Map();
    for (const n of [1.5,5,3,2,1,0,11,100, ...ints])
        if(!sample.has(select(n))) sample.set(select(n),n);
    const forms = [];
    for (const unit of units) {
        for (const unitDisplay of styles) {
            const nf = new Intl.NumberFormat(locale,{style:"unit",unit,unitDisplay,useGrouping:false});
            const variants = [...sample].map(([key,n])=>[key,pattern(nf.formatToParts(n))]);
            const base = (variants.find(([key])=>key==="x") || variants[0])[1];
            forms.push(intern("pattern",[base,...variants.filter(([,v])=>v!==base).map(([k,v])=>k+v)].join(";")));
        }
    }
    return [plural,intern("units",forms.join(","))];
}

for (const [i,locale] of locales.entries()) {
    if (i%10===0) gc();
    const options = new Intl.DurationFormat(locale).resolvedOptions();
    if (options.locale!==locale) throw Error(locale);
    const baseline = symbols(locale,"latn");
    const overrides = [];
    for (const system of systems) {
        if (system==="latn") continue;
        const id = symbols(locale,system);
        if (id!==baseline) overrides.push(system+"="+id);
    }
    const lists=styles.map(style=>list(locale,style));
    row("locale",locale,[options.numberingSystem,...unitForms(locale),...lists,baseline,...overrides].join(","));
}
