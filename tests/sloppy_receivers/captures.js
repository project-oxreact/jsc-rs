// SPDX-License-Identifier: BSD-3-Clause
function f(a = this, b = () => this) { return [a, b, () => this, eval("this")]; }
let a = f.call(1);
fullGC();
print(a[0] === a[1](), a[0] === a[2](), a[0] === a[3], typeof a[0]);
function* gen() {
    let x = this;
    yield this;
    return () => x === this;
}
let g = gen.call('ok');
print(typeof g.next().value);
fullGC();
print(g.next().value());
async function run() {
    let x = this;
    await 0;
    print('async', typeof this, this === x);
}
run.call(false);
