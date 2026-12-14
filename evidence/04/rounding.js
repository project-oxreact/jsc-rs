// SPDX-License-Identifier: BSD-3-Clause
const Y = Temporal.PlainYearMonth;
const starts = [new Y(2024, 1), new Y(2024, 1, 'iso8601', 31), new Y(2025, 7)];
const ends = [
    new Y(2024, 1), new Y(2024, 2), new Y(2024, 6), new Y(2024, 7),
    new Y(2025, 1), new Y(2023, 1), new Y(2025, 12), new Y(2023, 12, 'iso8601', 31),
];
const units = [['year', 1], ['month', 2], ['month', 5], ['month', 12]];
const modes = ['floor', 'ceil', 'trunc', 'expand', 'halfExpand', 'halfEven'];
for (const a of starts) {
    for (const b of ends) {
        for (const method of ['until', 'since']) {
            for (const [unit, inc] of units) {
                for (const mode of modes) {
                    let out;
                    try {
                        out = a[method](b, {
                            smallestUnit: unit, roundingIncrement: inc, roundingMode: mode,
                        }).toString();
                    } catch (error) {
                        out = error.name;
                    }
                    print(a.toString({calendarName: 'always'}), b.toString({calendarName: 'always'}),
                          method, unit, inc, mode, out);
                }
            }
        }
    }
}
