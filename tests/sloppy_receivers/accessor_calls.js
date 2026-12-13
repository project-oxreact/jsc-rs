// SPDX-License-Identifier: BSD-3-Clause
let g = createGlobalObject();
let get = g.eval('(function() { return this; })');
let set = g.eval('(function(v) { v.receiver = this; })');
let proxy = new Proxy(get, {
    apply(t, x, args) {
        print('trap', typeof x);
        return Reflect.apply(t, x, args);
    }
});
Object.defineProperty(Number.prototype, 'field', { get: proxy, set });
print(Object.getOwnPropertyDescriptor(Number.prototype, 'field').get === proxy);
Object.defineProperty(String.prototype, 'bound', { get: get.bind(false) });
print('abc'.bound instanceof g.Boolean, 'abc'.bound !== 'abc'.bound);
let arg = {};
(7).field = arg;
fullGC();
print((8).field instanceof g.Number, arg.receiver instanceof g.Number, arg.receiver.valueOf());
let marker = {};
Object.defineProperty(Boolean.prototype, 'fail', {
    get() { throw marker; },
    set(x) { throw () => this; }
});
try { true.fail; } catch (e) { print(e === marker); }
try { false.fail = marker; } catch (e) {
    fullGC();
    print(e() instanceof Boolean, e().valueOf(), e() === e());
}
