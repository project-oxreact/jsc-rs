// SPDX-License-Identifier: BSD-3-Clause
// Run "$NATIVE_JSC" compound_data.js > compound_data.tsv in this directory.
// WebKit 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b, ICU 78.3, CLDR 48.
// Generated data is covered by Unicode-3.0 (LICENSE-UNICODE).
// For each locale, width and plural form, factor the Cartesian product
// into numerator prefixes, denominator suffixes and exceptional full forms.
const locales = new Set(read("number_data.tsv").trim().split("\n").map(s=>s.split("\t")[0]));
const units = Intl.supportedValuesOf("unit");
print(units.join("\t"));
const tables = new Map();
const ids = {zero:"z",one:"o",two:"t",few:"f",many:"m",other:"x"};
function pattern(parts) {
    return parts.filter(p=>!["decimal","fraction"].includes(p.type)).map(p=>{
        if (p.type==="integer") return "#";
        if (!["literal","unit"].includes(p.type) || /[|;\t\n]/.test(p.value)) throw new Error(p.type);
        return p.type[0]+p.value;
    }).join("|");
}
function factor(matrix,transpose) {
    const prefixes = matrix.map(row=>{
        const ordered=row.slice().sort();
        // Trim a few outliers such as irregular lexicalized units.
        const a=ordered[3], b=ordered.at(-4);
        let i=0;
        while(i<a.length && a[i]===b[i]) ++i;
        if(i>0 && /[\uD800-\uDBFF]/.test(a[i-1])) --i;
        return a.slice(0,i);
    });
    const suffixes = units.map((_,j)=>{
        const counts=new Map();
        matrix.forEach((row,i)=>{
            if (!row[j].startsWith(prefixes[i])) return;
            const suffix=row[j].slice(prefixes[i].length);
            counts.set(suffix,(counts.get(suffix)||0)+1);
        });
        return [...counts].sort((a,b)=>b[1]-a[1])[0]?.[0]??"";
    });
    const fields=[transpose,...prefixes,...suffixes];
    matrix.forEach((row,i)=>row.forEach((p,j)=>{
        if(prefixes[i]+suffixes[j]!==p) fields.push(i*units.length+j,p);
    }));
    return fields.map(s=>String(s).replace(/[\s\u061c\u200e\u200f]/g,c=>"\\"+c.charCodeAt(0).toString(16).padStart(4,"0"))).join("\t");
}
for(const locale of locales){
    const plural=new Intl.PluralRules(locale);
    const samples=new Map();
    for(const value of [1.5,5,3,2,1,0,11,100]){
        const id=ids[plural.select(value)];
        if(!samples.has(id))samples.set(id,value);
    }
    for(const unitDisplay of ["short","narrow","long"]){
        gc();
        const rows=new Map([...samples.keys()].map(id=>[id,units.map(()=>[])]));
        units.forEach((n,i)=>units.forEach(d=>{
            const f=new Intl.NumberFormat(locale,{style:"unit",unit:n+"-per-"+d,unitDisplay,useGrouping:false});
            for(const [id,value] of samples) rows.get(id)[i].push(pattern(f.formatToParts(value)));
        }));
        for(const [id,matrix] of rows) {
            const forward=factor(matrix,0);
            const reverse=factor(units.map((_,j)=>matrix.map(row=>row[j])),1);
            const table=forward.length<=reverse.length?forward:reverse;
            if(!tables.has(table)){
                tables.set(table,tables.size);
                print("*\t"+table);
            }
            print([locale,unitDisplay,id,tables.get(table)].join("\t"));
        }
    }
}
