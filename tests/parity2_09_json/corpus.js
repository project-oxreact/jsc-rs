// JSON.parse over repeated names and strings, key order, duplicates, numbers,
// escapes, the prototype, the reviver, deep nesting and rejected texts.
function show(v) {
    if (typeof v === "number") return Object.is(v, -0) ? "-0" : String(v);
    if (typeof v === "string") return JSON.stringify(v);
    if (v === null || typeof v !== "object") return String(v);
    if (Array.isArray(v)) return "[" + v.map(show).join(",") + "]";
    return "{" + Object.getOwnPropertyNames(v).map(k => JSON.stringify(k) + ":" + show(v[k])).join(",") + "}";
}
function run(text) {
    try { print(show(JSON.parse(text))); }
    catch (e) { print(e.constructor.name + ": " + e.message); }
}
run('[{"a":1,"b":"x","c":null,"d":false},{"a":2,"b":"x","c":null,"d":true},{"d":0,"b":"x","a":"x"}]');
run('{"b":1,"2":2,"a":3,"1":4,"b":5,"2":6,"01":7,"4294967294":8,"4294967295":9}');
run('[0,-0,7,-7,123456789012345,-123456789012345,1234567890123456,9007199254740993,1.5,-2e3,1E400,5e-324]');
run('["","a\\nb","a\\u0041b","x\\"y","\\ud800","plain run of text that is longer than thirty two code units long","plain run of text that is longer than thirty two code units long"]');
run('{"\\u0061":1,"a":2,"":3,"":4}');
const many = "{" + Array.from({ length: 40 }, (_, i) => '"k' + i + '":"v' + i + '"').join(",") + "}";
run("[" + many + "," + many + "]");
run('{"__proto__":{"polluted":1},"constructor":2,"toString":"3"}');
var parsed = JSON.parse('{"__proto__":{"polluted":1}}');
print(Object.getPrototypeOf(parsed) === Object.prototype, parsed.polluted, ({}).polluted);
var calls = 0;
Object.defineProperty(Object.prototype, "guarded", { set() { ++calls; }, configurable: true });
var own = JSON.parse('[{"guarded":1},{"guarded":2}]');
print(own[0].guarded, own[1].guarded, calls);
delete Object.prototype.guarded;
var twins = JSON.parse('[{"s":"same"},{"s":"same"}]');
twins[0].s += "!";
twins[0].extra = 1;
print(show(twins));
print(show(JSON.parse('{"a":[1,"x","x"],"b":{"a":"x"}}', function (k, v, c) {
    if (c && c.source !== undefined) return typeof v + ":" + c.source;
    return v;
})));
var deep = "[".repeat(5000) + "]".repeat(5000);
var node = JSON.parse(deep), depth = 0;
while (node.length) { node = node[0]; ++depth; }
print(depth);
for (const bad of ['', '{', '[1,]', '{"a":1,}', '{a:1}', '"abc', '"a\u0001b"', '"\\x"', '"\\u12"', '"\\u12zz"', '01', '-', '1.', '1e', '-01', '+1', '.5', 'tru', '[1 2]', '{"a" 1}', "'a'", '1 2'])
    run(bad);
// Shared text whose first holder is overwritten, read back after allocation
// pressure and a collection; then mutation through one holder only, and a
// reviver that makes the result cyclic.
function churn() {
    for (let i = 0; i < 20000; ++i) ({ s: "junk" + i });
    if (typeof gc === "function") gc();
}
var dup = JSON.parse('[{"a":"keep","a":1,"b":"keep"},{"a":"keep"},"keep"]');
churn();
print(show(dup));
var item = '{"x":"tag","x":"other","y":"tag"}';
var lots = JSON.parse("[" + Array(3000).fill(item).join(",") + "]");
churn();
print(lots.length, lots.every(o => o.x === "other" && o.y === "tag"));
lots[0].y = "changed";
delete lots[1].y;
print(lots[0].y, lots[1].y, lots[2].y);
var cyclic = JSON.parse('[{"s":"loop"},{"s":"loop"},"loop"]', function (k, v) {
    if (k === "1") { v.back = this; this[0].s = "replaced"; churn(); }
    return v;
});
churn();
print(cyclic[1].back === cyclic, cyclic[0].s, cyclic[1].s, cyclic[2]);
// Objects that share, extend and diverge from one member sequence, then stop
// sharing through deletion, redefinition and new members.
var text = '[{"a":1,"b":2,"c":3},{"a":4,"b":5,"c":6},{"a":7,"c":8,"b":9},{"b":0,"a":1},' +
    '{"a":2,"b":3,"d":4},{"a":5,"b":6,"c":7,"a":8},{"__proto__":1,"a":2},{"__proto__":{"a":3},"a":4}]';
var shared = JSON.parse(text);
print(show(shared));
delete shared[0].b;
Object.defineProperty(shared[1], "a", { writable: false, enumerable: false });
shared[2].z = 1;
Object.setPrototypeOf(shared[3], null);
churn();
print(show(shared));
print(show(JSON.parse(text)));
print(Object.keys(shared[1]).join(), Object.getOwnPropertyDescriptor(shared[4], "a").writable);
var order = [];
print(show(JSON.parse(text, function (k, v) {
    order.push(k);
    if (k === "a") churn();
    if (k === "b" && v === 2) return undefined;
    return v;
})));
print(order.join());
// The only holder of a shared string is overwritten at once, and the text
// comes back after thousands of allocations inside the same parse.
var ghost = JSON.parse('[{"a":"ghost","a":0},' + Array(3000).fill('{"n":1}').join(",") + ',"ghost",{"g":"ghost"}]');
churn();
print(ghost.length, ghost[0].a, ghost[3001], ghost[3002].g);
