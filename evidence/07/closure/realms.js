// SPDX-License-Identifier: BSD-3-Clause
// Brand checks must reject lookalikes but accept genuine foreign slots.
const foreign = $262.createRealm().global.Temporal;
const local = Temporal;
const pairs = [
    ["Instant", [-1n]],
    ["Duration", [1, 2, 3]],
    ["PlainTime", [23, 59, 59, 1, 2, 3]],
    ["PlainDate", [2024, 3, 25, "hebrew"]],
    ["PlainDateTime", [2024, 3, 25, 1, 2, 3, 4, 5, 6, "persian"]],
    ["PlainYearMonth", [2024, 3, "japanese", 5]],
    ["PlainMonthDay", [2, 29, "buddhist", 2024]],
    ["ZonedDateTime", [-1n, "+05:45", "roc"]]
];
function rejects(action, type) {
    try { action(); throw "accepted"; }
    catch (e) { if (!(e instanceof type)) throw e; print(e.name); }
}
for (const [name, args] of pairs) {
    const a = Reflect.construct(local[name], args);
    const b = Reflect.construct(foreign[name], args);
    const proto = local[name].prototype;
    gc();
    if (proto === foreign[name].prototype || Object.getPrototypeOf(b) !== foreign[name].prototype)
        throw "realm";
    const left = proto.toString.call(b);
    const right = foreign[name].prototype.toString.call(a);
    if (left !== right) throw "different slots";
    print(name, left);
    rejects(() => proto.toString.call(Object.create(proto)), TypeError);
    rejects(() => proto.toString.call(new Proxy(b, {})), TypeError);
}
const Z = local.ZonedDateTime;
const z = new Z(5n, "UTC", "persian");
const other = new foreign.ZonedDateTime(5n, "UTC", "persian");
Object.defineProperty(other, "timeZoneId", {get() { throw "slot lookup"; }});
gc();
print(z.equals(other), other.equals(z), z.equals(other.withTimeZone("+01:00")),
      z.equals(other.withCalendar("hebrew")), z.equals(z.toString()));
rejects(() => Z.prototype.equals.call({}, {get calendar() {throw "argument before receiver"}}), TypeError);
rejects(() => z.equals("bad"), RangeError);

let order = "";
const target = new Proxy(function () {}, {
    get(t, key) { order += String(key); gc(); return Z.prototype; }
});
const epoch = {valueOf() { order += "value "; gc(); return 5n; }};
print(Reflect.construct(Z, [epoch, "+02:30"], target).toString(), order);
order = "";
rejects(() => Reflect.construct(Z, [epoch, "bogus"], target), RangeError);
print(order.trim());
