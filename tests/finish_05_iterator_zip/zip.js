var log = [];
function note(x) { log.push(x); }
function str(v) { if (Array.isArray(v)) return "[" + v.map(str).join(",") + "]"; if (v === null) return "null"; if (typeof v === "object") return "{" + Object.keys(v).map(k => k + ":" + str(v[k])).join(",") + "}"; return String(v); }
function show(label, f) { log = []; var r; try { r = str(f()); } catch (e) { r = "THROW " + e.constructor.name + ": " + e.message; } if (log.length) print(label, "=>", r, "| " + log.join(" ")); else print(label, "=>", r); }
function it(name, values, opts = {}) {
  var i = 0;
  var o = {
    get next() { note(name + ".get-next"); if (opts.badNext) return opts.badNext; return function () {
      note(name + ".next");
      if (opts.throwAt === i) throw new RangeError(name + " next");
      if (opts.badResult === i) return 1;
      var at = i++;
      if (at < values.length) return { get done() { note(name + ".done"); if (opts.throwDone === at) throw new RangeError(name + " done"); return false; }, get value() { note(name + ".value"); if (opts.throwValue === at) throw new RangeError(name + " value"); return values[at]; } };
      return { get done() { note(name + ".done"); return true; }, get value() { note(name + ".value-after-done"); return 99; } };
    }; },
    get return() { note(name + ".get-return"); if (opts.noReturn) return undefined; return function () { note(name + ".return"); if (opts.throwReturn) throw new SyntaxError(name + " return"); if (opts.badReturn) return 5; return { done: true }; }; },
    [Symbol.iterator]() { note(name + ".iterator"); return this; }
  };
  return o;
}
function options(mode, padding) { return new Proxy({ mode, padding }, { get(t, k) { note("options." + String(k)); return t[k]; }, has() { note("has"); return true; } }); }
function outer(items, opts) { return it("outer", items, opts); }
function drain(z) { var out = []; for (;;) { var r = z.next(); note("|" + str(r)); if (r.done) return out; out.push(r.value); if (out.length > 20) return out; } }

for (var mode of [undefined, "shortest", "longest", "strict"]) {
  for (var [an, a, b] of [["even", [1, 2], [3, 4]], ["aShort", [1], [3, 4]], ["bShort", [1, 2], [3]], ["emptyA", [], [3]], ["both", [], []]]) {
    show(mode + " " + an, () => drain(Iterator.zip([it("a", a), it("b", b), it("c", b)], options(mode))));
  }
  show(mode + " none", () => drain(Iterator.zip([], options(mode))));
  show(mode + " single", () => drain(Iterator.zip([it("a", [1])], options(mode))));
  for (var fail of ["throwAt", "throwDone", "throwValue", "badResult"]) for (var who of [0, 1, 2]) {
    var mk = k => it("abc"[k], [1, 2], k === who ? { [fail]: 1 } : {});
    show(mode + " " + fail + " " + "abc"[who], () => drain(Iterator.zip([mk(0), mk(1), mk(2)], options(mode))));
  }
  for (var rf of ["throwReturn", "badReturn", "noReturn"]) {
    show(mode + " " + rf + " short", () => drain(Iterator.zip([it("a", [1, 2], { [rf]: true }), it("b", [3]), it("c", [5, 6], { [rf]: true })], options(mode))));
    show(mode + " " + rf + " return()", () => { var z = Iterator.zip([it("a", [1, 2], { [rf]: true }), it("b", [3, 4]), it("c", [5, 6], { throwReturn: true })], options(mode)); z.next(); note("--"); var r = z.return(); note("|" + str(r)); note("|" + str(z.next())); note("|" + str(z.return())); return 0; });
    show(mode + " " + rf + " return before next", () => { var z = Iterator.zip([it("a", [1], { [rf]: true }), it("b", [3]), it("c", [5])], options(mode)); note("--"); try { note("|" + str(z.return())); } finally { note("|" + str(z.next())); note("|" + str(z.return())); } return 0; });
    show(mode + " " + rf + " fail closes", () => drain(Iterator.zip([it("a", [1, 2], { [rf]: true }), it("b", [3, 4], { throwAt: 1 }), it("c", [5, 6], { throwReturn: true })], options(mode))));
  }
  show(mode + " strict k throws", () => drain(Iterator.zip([it("a", []), it("b", [], { throwDone: 0 }), it("c", [1])], options(mode))));
  show(mode + " strict k more", () => drain(Iterator.zip([it("a", []), it("b", []), it("c", [1], { throwReturn: true }), it("d", [])], options(mode))));
  show(mode + " duplicate", () => { var x = it("x", [1, 2, 3]); return drain(Iterator.zip([x, it("b", [7, 8]), x], options(mode))); });
}
// Arguments and options.
for (var bad of [undefined, null, 1, "ab", true, Symbol("s")]) show("iterables " + String(bad), () => Iterator.zip(bad));
for (var bad of [null, 1, "x", true]) show("options " + String(bad), () => Iterator.zip([], bad));
for (var bad of [null, 1, "Shortest", "", {}, new String("shortest")]) show("mode " + str(bad), () => Iterator.zip([], { mode: bad }));
for (var bad of [null, 1, "x", true]) { show("padding " + String(bad), () => Iterator.zip([], { mode: "longest", padding: bad })); show("padding ignored " + String(bad), () => typeof Iterator.zip([], { mode: "shortest", padding: bad })); }
show("options function", () => { var f = function () {}; f.mode = "longest"; return drain(Iterator.zip([[1], [2, 3]], f)); });
show("mode getter throws", () => Iterator.zip([it("a", [])], { get mode() { throw new EvalError("mode"); } }));
show("padding getter throws", () => Iterator.zip([it("a", [])], { mode: "longest", get padding() { throw new EvalError("padding"); } }));
// Opening the inputs.
show("no iterator", () => Iterator.zip({}));
show("iterator not callable", () => Iterator.zip({ [Symbol.iterator]: 3 }));
show("iterator returns primitive", () => Iterator.zip({ [Symbol.iterator]() { return 3; } }));
show("iterator throws", () => Iterator.zip({ [Symbol.iterator]() { throw new EvalError("open"); } }));
for (var bad of [undefined, null, 1, "str", true]) show("element " + String(bad), () => Iterator.zip(outer([it("a", [1]), it("b", [2], { throwReturn: true }), bad])));
show("element without @@iterator", () => drain(Iterator.zip([{ i: 0, next() { return { done: this.i > 1, value: this.i++ }; } }])));
show("element @@iterator primitive", () => Iterator.zip(outer([it("a", [1]), { [Symbol.iterator]() { return 1; } }])));
show("element @@iterator not callable", () => Iterator.zip(outer([it("a", [1]), { [Symbol.iterator]: 4 }])));
show("element next getter throws", () => Iterator.zip(outer([it("a", [1]), { get next() { throw new EvalError("nx"); } }])));
show("outer throwAt", () => Iterator.zip(outer([it("a", [1]), it("b", [2], { throwReturn: true }), it("c", [3])], { throwAt: 2 })));
show("outer throwDone", () => Iterator.zip(outer([it("a", [1]), it("b", [2])], { throwDone: 1 })));
show("outer throwValue", () => Iterator.zip(outer([it("a", [1]), it("b", [2])], { throwValue: 1 })));
show("outer badResult", () => Iterator.zip(outer([it("a", [1]), it("b", [2])], { badResult: 1 })));
show("outer badNext", () => Iterator.zip(outer([1], { badNext: 5 })));
show("element badNext", () => drain(Iterator.zip([it("a", [1], { badNext: 5 }), it("b", [2])])));
// Padding iterator.
for (var [pn, pv, po] of [["short", [7], {}], ["exact", [7, 8, 9], {}], ["long", [7, 8, 9, 10], {}], ["empty", [], {}], ["throwAt", [7, 8], { throwAt: 1 }], ["throwValue", [7, 8], { throwValue: 1 }], ["closeThrows", [7, 8, 9, 10], { throwReturn: true }], ["badReturn", [7, 8, 9, 10], { badReturn: true }]])
  show("padding " + pn, () => drain(Iterator.zip([it("a", [1]), it("b", [2, 3]), it("c", [])], { mode: "longest", padding: it("p", pv, po) })));
show("padding no iterator", () => Iterator.zip([it("a", [1]), it("b", [1], { throwReturn: true })], { mode: "longest", padding: {} }));
// Re-entrancy.
for (var when of ["next", "return", "return-initial"]) for (var call of ["next", "return"]) {
  show("reentrant " + call + " in " + when, () => {
    var z; var probe = () => { try { note("inner|" + str(z[call]())); } catch (e) { note("inner " + e.constructor.name + ": " + e.message); } };
    var x = { next() { if (when === "next") probe(); return { done: false, value: 1 }; }, return() { if (when !== "next") probe(); return {}; } };
    z = Iterator.zip([x, it("b", [2, 3])]);
    if (when === "return-initial") return z.return();
    var first = z.next(); if (when === "return") return z.return(); return first;
  });
}
// Results, shape and identity.
show("fresh arrays", () => { var z = Iterator.zip([[1, 2], [3, 4]]); var a = z.next().value; a.push(9); var b = z.next().value; return [a, b, Object.getPrototypeOf(a) === Array.prototype, a !== b]; });
show("setters on Array.prototype unused", () => { var hits = 0; var input = [[1], [2]]; Object.defineProperty(Array.prototype, "3", { set() { hits++; }, configurable: true }); try { var out = []; for (var v of Iterator.zip([[1], [2], [3], [4]])) out = v; return [out.length, out[3], hits]; } finally { delete Array.prototype[3]; } });
show("getters on Array.prototype unused", () => { Object.defineProperty(Array.prototype, "0", { get() { return 41; }, configurable: true }); try { var z = Iterator.zip([], { mode: "longest" }); return z.next().done; } finally { delete Array.prototype[0]; } });
show("brand", () => { var z = Iterator.zip([]); return [Object.prototype.toString.call(z), Object.getPrototypeOf(z) === Object.getPrototypeOf([1].values().map(x => x)), z instanceof Iterator, z[Symbol.iterator]() === z]; });
show("function shape", () => [Iterator.zip.length, Iterator.zip.name, JSON.stringify(Object.getOwnPropertyDescriptor(Iterator, "zip"), (k, v) => typeof v === "function" ? "fn" : v), String(Iterator.zip).replace(/\s+/g, " ")]);
show("not a constructor", () => new Iterator.zip([]));
show("helpers compose", () => Iterator.zip([[1, 2, 3], [4, 5, 6]]).map(p => p[0] * p[1]).filter(x => x > 4).toArray());
show("garbage", () => { function make(n) { return { i: 0, next() { var junk = []; for (var k = 0; k < 200; k++) junk.push({ k, s: "s" + k }); return this.i < n ? { done: false, value: { at: this.i++ } } : { done: true }; } }; }
  var z = Iterator.zip([make(30), make(40)], { mode: "longest", padding: [{ pad: "A" }, { pad: "B" }] }); var last; var n = 0; for (var v of z) { last = v; n++; } return [n, str(last)]; });
show("proxy iterables", () => { function p(t, name) { return new Proxy(t, { get(o, k) { note(name + "." + String(k)); var v = Reflect.get(o, k); return typeof v === "function" ? v.bind(o) : v; } }); } return drain(Iterator.zip(p([p([1, 2], "a"), [3]], "outer"), p({ mode: "longest", padding: p([0, 9], "pad") }, "opt"))); });
show("revoked options", () => { var r = Proxy.revocable({}, {}); r.revoke(); return Iterator.zip([], r.proxy); });
show("second realm", () => { var other = $.createRealm().global; var z = other.Iterator.zip([[1], [2]]); var step = z.next(); var out = [z instanceof other.Iterator, z instanceof Iterator, step instanceof other.Object, step.value instanceof other.Array, step.value instanceof Array]; try { other.Iterator.zip(1) } catch (e) { out.push(e instanceof other.TypeError, e instanceof TypeError) } var mine = Iterator.zip([[1]]); var borrowed = other.Iterator.zip([]).next.call(mine); out.push(str(borrowed)); return out; });
show("borrowed next on non-helper", () => Iterator.zip([]).next.call({}));
show("map helper return still works", () => { var z = [1, 2].values().map(x => x); z.next(); return z.return(); });
show("forced collection", () => { function make(tag) { var i = 0; return { [Symbol.iterator]() { return { next() { gc(); return i < 3 ? { done: false, value: { id: tag + (i++) } } : (gc(), { done: true }); }, return() { gc(); note(tag + ".closed"); return {}; } }; } }; }
  var z = Iterator.zip([make("a"), make("b")], { mode: "longest", padding: [{ id: "pa" }, { id: "pb" }] }); gc(); var out = []; for (var v of z) { gc(); out.push(v); } var y = Iterator.zip([make("c"), make("d")]); gc(); y.return(); var w = Iterator.zip([make("e"), make("f")]); w.next(); gc(); w.return(); return out; });
