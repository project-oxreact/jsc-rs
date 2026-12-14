// Generate the CLDR category inventory and category-pair range matrix with
// pinned JSCOnly. See LICENSE-UNICODE. Columns use the order in resolvedOptions.
const samples = [0,1,2,3,4,5,6,7,8,9,10,11,12,20,21,22,100,101,1.5,2.5,1e6];
for (const id of "en de fr es it pt pt-PT nl ru pl sv hi bn ar fa he zh ja ko th sl gv".split(" ")) {
    for (const type of ["cardinal", "ordinal"]) {
        const p = new Intl.PluralRules(id, {type});
        const categories = p.resolvedOptions().pluralCategories;
        const values = categories.map(c => samples.find(n => p.select(n) === c));
        if (values.includes(undefined)) throw new Error(id + " missing category");
        const ranges = values.flatMap(a => values.map(b => p.selectRange(a,b)));
        print([id, type, categories.join(","), ranges.join(",")].join("\t"));
    }
}
