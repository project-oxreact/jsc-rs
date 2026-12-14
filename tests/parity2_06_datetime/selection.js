// SPDX-License-Identifier: BSD-3-Clause
const d = new Date(1582999312789);
for(const locale of [undefined,["zz","de-DE"],"fr-FR","ar-EG"]) {
    for(const options of [{},{weekday:"long"},{hour:"numeric",month:"long"},
                          {timeStyle:"short"},{dateStyle:"full"},{fractionalSecondDigits:2}]) {
        const f = new Intl.DateTimeFormat(locale,options);
        const fields = [f.resolvedOptions(),f.format(d),f.formatToParts(d)];
        for(const method of ["toLocaleString","toLocaleTimeString","toLocaleDateString"]) {
            try {fields.push(d[method](locale,options))}
            catch(error){fields.push(error.name)}
        }
        print(JSON.stringify(fields));
    }
}
