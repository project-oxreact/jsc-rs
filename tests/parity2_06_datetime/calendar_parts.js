// SPDX-License-Identifier: BSD-3-Clause
// Exercise the data independently of the Temporal constructor calendar set.
for (const calendar of ["coptic","dangi","chinese","hebrew","islamic-umalqura","gregory","unknown"]) {
    const f = new Intl.DateTimeFormat("en", {
        calendar, timeZone:"Asia/Seoul", year:"numeric",month:"long",day:"numeric"
    });
    const start = Date.UTC(2024,1,8), end = Date.UTC(2024,1,11);
    print(f.resolvedOptions().calendar, f.format(start),JSON.stringify(f.formatToParts(start)));
    print(f.formatRange(start,end),JSON.stringify(f.formatRangeToParts(start,end)));
}
