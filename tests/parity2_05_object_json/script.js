// Object and JSON operations observed through getters, proxies, exceptions,
// key order and collection. Each scenario runs often enough to reach the
// compiled tiers, then prints what the last round observed.
var log;
function note(s) { log.push(s); }
function show(v) { try { return JSON.stringify(v); } catch (e) { return e.constructor.name + ": " + e.message; } }
function caught(f) { try { return show(f()); } catch (e) { return "threw " + (e && e.constructor ? e.constructor.name : "") + " " + (e && e.message !== undefined ? e.message : e); } }

function noisy(tag) {
    var o = { b: 2 };
    Object.defineProperty(o, "a", { enumerable: true, get: function () { note(tag + ".a"); return 1; } });
    o[10] = "ten"; o[2] = "two";
    o[Symbol.for("s")] = "sym";
    Object.defineProperty(o, "hidden", { get: function () { note("hidden!"); return 0; } });
    Object.defineProperty(o, "c", { enumerable: true, get: function () { note(tag + ".c"); gc(); return { deep: [tag, 3] }; } });
    return o;
}

function trapped(target) {
    var handler = {};
    ["get", "ownKeys", "getOwnPropertyDescriptor", "defineProperty", "set", "has", "getPrototypeOf", "preventExtensions", "isExtensible"].forEach(function (name) {
        handler[name] = function () {
            var key = arguments[1];
            note(name + (typeof key === "object" || key === undefined ? "" : ":" + String(key)));
            return Reflect[name].apply(null, arguments);
        };
    });
    return new Proxy(target, handler);
}

var scenarios = {
    keys: function () { var o = noisy("k"); return [Object.keys(o), Object.getOwnPropertyNames(o), Reflect.ownKeys(o).map(String)]; },
    values: function () { var o = noisy("v"); return [Object.values(o), Object.entries(o)]; },
    assign: function () { var o = noisy("s"); var t = Object.assign({ z: 0 }, o, { y: 1 }); return [Object.keys(t), t]; },
    spread: function () { var o = noisy("p"); var t = { ...o, z: 1 }; var { a, ...rest } = t; return [Object.keys(t), rest]; },
    stringify: function () { return JSON.stringify(noisy("j"), null, 1); },
    replacer: function () {
        return JSON.stringify(noisy("r"), function (k, v) { note("replace:" + k); return v; });
    },
    list: function () { return JSON.stringify(noisy("l"), ["c", "a", "deep", "2", "a"]); },
    toJSON: function () {
        var o = { x: { toJSON: function (k) { note("toJSON:" + k); gc(); return [k, this === o.x]; } } };
        o.y = [o.x, 1n === 1n, undefined, function () {}, Symbol("q"), NaN, -0];
        return JSON.stringify(o);
    },
    reviver: function () {
        return JSON.parse('{"b":1,"a":[2,{"c":3}],"1":4,"0":5}', function (k, v) { note("revive:" + k); gc(); return v; });
    },
    parseKeys: function () {
        var o = JSON.parse('{"b":1,"a":2,"10":3,"2":4,"__proto__":5,"a":6}');
        return [Object.keys(o), o, Object.getPrototypeOf(o) === Object.prototype];
    },
    proxyKeys: function () { var p = trapped(noisy("q")); return [Object.keys(p), Object.entries(p)]; },
    proxyJSON: function () { return JSON.stringify(trapped({ b: [1, 2], a: { n: null } })); },
    proxyAssign: function () { var t = trapped({}); Object.assign(t, trapped({ m: 1, n: 2 })); return Object.keys(t); },
    proxyFreeze: function () { var p = trapped({ m: 1 }); Object.freeze(p); return [Object.isFrozen(p)]; },
    proxyForIn: function () { var out = []; for (var k in trapped({ m: 1, n: 2 })) out.push(k); return out; },
    throwing: function () {
        var o = { first: 1, get second() { note("second"); throw new RangeError("from getter"); }, get third() { note("third!"); return 3; } };
        return [caught(function () { return Object.values(o); }), caught(function () { return JSON.stringify(o); }),
                caught(function () { return Object.assign({}, o); }), caught(function () { return { ...o }; })];
    },
    cycle: function () {
        var o = { a: {} }; o.a.back = o;
        return [caught(function () { return JSON.stringify(o); }), caught(function () { return JSON.stringify({ big: 1n }); }),
                caught(function () { return JSON.parse("{bad"); })];
    },
    mutate: function () {
        var o = { get a() { delete o.b; o.d = 4; return 1; }, b: 2, c: 3 };
        var first = Object.entries(o);
        var p = { get a() { delete p.b; p.d = 4; return 1; }, b: 2, c: 3 };
        return [first, JSON.stringify(p)];
    },
    inherited: function () {
        var base = { inherited: 1 }; var o = Object.create(base); o.own = 2;
        var out = []; for (var k in o) out.push(k);
        base.later = 3;
        for (var k in o) out.push(k);
        return [out, Object.keys(o), JSON.stringify(o)];
    },
};

for (var name in scenarios) {
    var result;
    for (var round = 0; round < 60; ++round) {
        log = [];
        result = caught(scenarios[name]);
    }
    print(name, result);
    print(name, "order:", "[" + log.join(" ") + "]");
}
