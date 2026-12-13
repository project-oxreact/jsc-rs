// SPDX-License-Identifier: BSD-3-Clause
for (let [C, x] of [[Number, 0], [String, 'ok'], [Boolean, false],
                    [BigInt, 3n], [Symbol, Symbol('s')]]) {
    let saved, arg;
    for (let key of ['slot', Symbol('slot')]) {
        Object.defineProperty(C.prototype, key, {
            get() { return this; },
            set(v) { saved = () => this; arg = v; }
        });
        let a = x[key];
        x[key] = x;
        fullGC();
        let b = saved();
        print(typeof x, a instanceof C, b instanceof C, a !== b,
              a !== x[key], b === saved(), b.valueOf() === x, arg === x);
    }
}
