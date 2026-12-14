// What JSON.parse materializes, each case beside a control showing that the
// check would notice the other behaviour. Strings print as code units so that
// unpaired surrogates stay visible.
function units(s) { var out = []; for (var i = 0; i < s.length; ++i) out.push(s.charCodeAt(i).toString(16)); return out.join("."); }
function show(v) {
    if (typeof v === "string") return "'" + units(v);
    if (v === null || typeof v !== "object") return String(v);
    if (Array.isArray(v)) return "[" + v.map(show).join(",") + "]";
    return "{" + Object.getOwnPropertyNames(v).map(k => units(k) + ":" + show(v[k])).join(",") + "}";
}
function range(n, f) { return Array.from({ length: n }, (_, i) => f(i)); }

// Duplicate keys: the first position and the last value, against distinct keys.
print(show(JSON.parse('[{"a":1,"b":2,"a":3},{"a":1,"b":2,"c":3},{"1":1,"0":2,"1":3},{"__proto__":1,"x":2,"__proto__":3}]')));
for (const n of [7, 9, 17, 70, 200]) {
    var members = range(n, i => '"k' + i + '":' + i);
    var text = "[{" + members.concat('"k0":-1', '"k' + (n - 1) + '":-2').join(",") + "},{" + members.join(",") + "}]";
    for (var round = 0; round < 2; ++round) {
        var pair = JSON.parse(text), keys = Object.keys(pair[0]);
        print(n, keys.length, keys[0], keys[n - 1], pair[0].k0, pair[0]["k" + (n - 1)], pair[1].k0, pair[1]["k" + (n - 1)], Object.keys(pair[1]).join() === keys.join());
    }
}

// Inherited setters and read-only properties: assignment meets them, parsing does not.
var calls = "";
for (const [target, name] of [[Object.prototype, "s"], [Object.prototype, "0"], [Array.prototype, "1"]])
    Object.defineProperty(target, name, { set(v) { calls += name + "=" + v + ";"; }, get() { return "inherited"; }, configurable: true });
Object.defineProperty(Object.prototype, "ro", { value: "fixed", writable: false, configurable: true });
// Nothing is formatted while the setters are installed: they would intercept
// the formatter's own arrays.
var assigned = {}; assigned.s = 1; assigned[0] = 2; assigned.ro = 3; var holes = []; holes[1] = 4;
var byAssignment = calls;
calls = "";
var parsed = JSON.parse('[{"s":1,"0":2,"ro":3},[5,6],{"s":7,"0":8,"ro":9}]');
var byParsing = calls;
delete Object.prototype.s; delete Object.prototype[0]; delete Array.prototype[1]; delete Object.prototype.ro;
print("assigned", byAssignment, show(assigned), holes.length);
print("parsed", byParsing.length, show(parsed));

// Reviver deletion: of the visited member, of a later sibling, and refused.
var source = '{"a":1,"b":{"x":1,"y":2},"c":[1,2,3],"d":4,"e":5}';
var seen = [];
print(show(JSON.parse(source, function (k, v) {
    seen.push(k);
    if (k === "a") { delete this.d; Object.defineProperty(this, "e", { configurable: false }); }
    if (k === "x" || k === "1" || k === "e") return undefined;
    return v;
})));
print(seen.join());
print(show(JSON.parse(source)));

// Large and non-canonical indices.
var odd = JSON.parse('{"4294967296":1,"b":2,"4294967295":3,"4294967294":4,"9007199254740993":5,"100000000":6,"00":7,"-0":8,"1.5":9,"7":10}');
print(show(odd));
var sparse = JSON.parse('[{"4294967294":1},{"4294967295":1}]');
print(sparse[0].length, Object.keys(sparse[0]).join(), Object.keys(sparse[1]).join());
var long = JSON.parse("[" + range(70000, i => i % 7).join() + "]");
print(long.length, long[65535], long[65536], long[69999], 70000 in long);

// Unpaired surrogates, escaped and raw, as names and values.
var lone = '["\\ud800","\\udc00x","\\ud83d\\ude00","\ud801",{"\\ud800":"\\ud800","\\udc00":1,"\ud800":2},{"\\ud800":"\\udc00","\\ud801":3}]';
print(show(JSON.parse(lone)));

// The cache bound: 16 entries of at most 32 code units, repeated and crossed.
for (const count of [15, 16, 17, 40]) {
    var row = "{" + range(count, i => '"n' + i + '":"v' + i + '"').join(",") + "}";
    var rows = JSON.parse("[" + [row, row, row].join() + "]");
    rows[0]["n" + (count - 1)] = "changed";
    delete rows[1].n0;
    print(count, show(rows[2]) === show(JSON.parse(row)), rows[0]["n" + (count - 1)], rows[1]["n" + (count - 1)], Object.keys(rows[1]).length, Object.keys(rows[2]).length);
}
for (const length of [31, 32, 33]) {
    var word = "w".repeat(length - 1), a = word + "a", b = word + "b";
    var got = JSON.parse('[{"' + a + '":"' + a + '"},{"' + b + '":"' + b + '"},{"' + a + '":"' + b + '"},{"' + a + '":"' + a + '"}]');
    print(length, got.map(o => Object.keys(o)[0].slice(-1) + Object.values(o)[0].slice(-1)).join());
}

// The reviver's source text follows the member that won, and disappears once
// the walk has replaced the value.
function sources(text, edit) {
    var log = [];
    JSON.parse(text, function (k, v, context) {
        if (edit) edit.call(this, k);
        log.push(units(k) + "=" + ("source" in context ? context.source : "-"));
        return v;
    });
    print(log.join(" "));
}
for (const text of ['{"a":1,"a":2}', '{"a":1.0,"a":1}', '{"a":1,"a":1.0}', '{"a":[1],"a":2}', '{"a":2,"a":[1]}',
    '{"a":{"b":1},"a":{"b":1.0}}', '{"a":{"b":1,"c":2},"a":{"b":3}}', '{"a":[1,2],"a":[3]}', '{"a":"x","a":"x","b":"x"}',
    '{"__proto__":1,"__proto__":2.0}', '[{"a":1e0},{"a":1.0}]', '{"1":1,"1":1e0}'])
    sources(text);
sources('[1,2,3]', function (k) { if (k === "0") { this[1] = 2; this[2] = 9; } });
sources('{"a":1,"b":"s","c":true}', function (k) { if (k === "a") { this.b = "t"; delete this.c; this.c = true; } });
sources('{"a":0,"b":{"x":1},"c":[1]}', function (k) { if (k === "a") { this.b = { x: 1 }; this.c.push(2); } });

// Numbers on both sides of the 32-unit parse buffer, against invalid ones.
for (const size of [30, 31, 32, 33, 34, 80]) {
    var digits = "1234567890".repeat(9).slice(0, size - 2);
    var texts = ["0." + digits, digits + ".5", "-" + digits.slice(0, -1) + ".5", "-0." + "0".repeat(size - 3), "1e" + "0".repeat(size - 2)];
    var values = JSON.parse("[" + texts.join() + "]");
    print(size, values.map((v, i) => Object.is(v, Number(texts[i])) + ":" + (Object.is(v, -0) ? "-0" : v)).join(" "));
    for (const bad of ["0" + digits + ".5", digits + ".", digits + ".e1", digits + "e", digits + "x", "[" + digits + ".5,]"]) {
        try { print("accepted", JSON.parse(bad)); } catch (e) { print(e.name, e.message); }
    }
}
// Element names across digit boundaries and nesting, in one parse.
var nested = JSON.parse("[[0,1],2,[3,[4,5],6],[" + range(1001, i => i).join() + "],7]");
print(Object.keys(nested).join(), Object.keys(nested[2]).join(), Object.keys(nested[2][1]).join());
print(Object.keys(nested[3]).join() === range(1001, i => String(i)).join(), nested[3][9], nested[3][10], nested[3][99], nested[3][100], nested[3][999], nested[3][1000], nested[4]);
var names = [];
JSON.parse("[[1,2],[3],4,5,6,7,8,9,10,11,12]", function (k, v) { names.push(k); return v; });
print(names.join());
