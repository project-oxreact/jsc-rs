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
