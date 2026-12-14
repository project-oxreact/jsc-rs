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
// Fractional CLDR operands depend on visible precision (v), the digits
// including trailing zeros (f), or those without trailing zeros (t).
// Keep the full integer categories for every distinct fractional class.
function fractionRules(locale, ints, integers, zeros, base) {
    const rules = [1,2,3].map(v=>new Intl.PluralRules(locale,
        {minimumFractionDigits:v,maximumFractionDigits:v}));
    const at = (i,v,f)=>categories[rules[v-1].select(i+f/10**v)];
    // Most languages use one row for all nonzero fractions. Probe each
    // suffix at fixed precision, including the two-digit v=2 rules.
    const varies = [0,1,2].some(i=>ints.some(f=>
        (f>0 && at(i,3,f)!==base[i]) || (f>0 && f<100 && at(i,2,f)!==base[i])));
    if (!varies) return "";
    const rowFor = (v,f)=>ints.map(i=>at(i,v,f)).join("");
    const rows = ints.map(f=>rowFor(3, f || 200));
    const pairs = ints.slice(0,100).map(f=>f ? rowFor(2,f) : rows[0]);
    // A difference between .100 and .200 cannot be represented by f%100.
    // In CLDR 48 these rules use t, with any trailing zeros removed.
    const trimmed = rows[100]!==rows[0];
    const exact = rows.slice(0,100).some((x,i)=>x!==rows[i+100]);
    const precision = pairs.some((x,i)=>x!==rows[i]);
    const table = rows.slice(0,exact && !trimmed ? 200 : 100);
    if (precision) table.push(...pairs);
    const operand = trimmed ? "t" : exact ? "f" : "f%100";
    const key = (v,f)=>{
        if (precision && v===2) return table.length-100+f;
        if (trimmed) while (f%10===0) f/=10;
        return !trimmed && exact && f>=100 ? 100+f%100 : f%100;
    };
    for (const v of [1,2,3]) {
        for (let f=1; f<10**v; f++) {
            for (const i of [0,1,2]) {
                if (table[key(v,f)][i]!==at(i,v,f)) throw Error("fraction operands "+locale);
            }
        }
    }
    // The common plural selector indexes the fractional row by integer.
    // Intern its tables so all languages sharing a class reuse the same data.
    const ids = table.map(row=>intern("fractionPlural", [integers,zeros,row].join("/")));
    return ":"+intern("fractions",[operand, +precision, ...ids].join(","));
}

// CLDR 48 cardinal rules with modulo tests on the absolute number (n).
// ICU computes n in binary64 after formatting, but i, v and f come from
// the exact displayed digits. Only these modulo tests can distinguish
// rounding at large magnitudes from the usual integer/fraction tables.
// Source: ICU 78.3 plurals resource, cardinal rules (LICENSE-UNICODE).
const numberOperands = new Map([
    ["ar","n"], ["be","n"], ["br","n"], ["kw","n"], ["mt","n"],
    ["lt","n,f=0"], ["ro","n,v=0"], ["lv","n+f"], ["prg","n+f"]
]);

function unitForms(locale) {
    const rules = new Intl.PluralRules(locale);
    const visible = new Intl.PluralRules(locale,{minimumFractionDigits:1});
    const ints = Array.from({length:200},(_,i)=>i);
    const select = n=>categories[rules.select(n)];
    const fractions = ints.map(i=>select(i+.5));
    const integers = ints.map(select).join("");
    const zeros = ints.map(i=>categories[visible.select(i)]).join("");
    const plural = intern("plural",[integers,zeros,fractions.join("")].join("/"))
        + fractionRules(locale,ints,integers,zeros,fractions);
    // A nonzero multiple of a million can take a distinct category.
    // Generate both the integer and padded forms at the repeating index.
    const million = select(1000000);
    const padded = categories[visible.select(1000000)];
    const operand = numberOperands.get(locale.split("-")[0]);
    const extended = million!==integers[100] || padded!==zeros[100];
    if (operand || extended) {
        const replace = (row,c)=>row.slice(0,100)+c+row.slice(101);
        const override = extended ? intern("million",[
            replace(integers,million),replace(zeros,padded),fractions.join("")
        ].join("/")) : "";
        row("operand",locale,(operand || "i")+"|"+override);
    }
    const sample = new Map();
    for (const n of [1.5,5,3,2,1,0,11,100, ...ints,1000000])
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
