var log = [];
function note(x) { log.push(x); }
function str(v) { if (Array.isArray(v)) return "[" + v.map(str).join(",") + "]"; if (v !== null && typeof v === "object") return "{" + Object.keys(v).map(k => k + ":" + str(v[k])).join(",") + "}"; return String(v); }
function show(label, f) { log = []; var r; try { r = str(f()); } catch (e) { r = "THROW " + e.constructor.name + ": " + e.message; } if (log.length) print(label, "=>", r, "| " + log.join(" ")); else print(label, "=>", r); }
function it(n, o = {}) { var i = 0; return { __proto__: Iterator.prototype,
  get next() { note("get-next"); return function () { note("next"); if (o.throwAt === i) throw new EvalError("step"); if (o.badAt === i) return 1; var at = i++; return { get done() { note("done"); if (o.throwDone === at) throw new EvalError("done"); return at >= n; }, get value() { note("value"); if (o.throwValue === at) throw new EvalError("value"); return at; } }; }; },
  get return() { note("get-return"); if (o.noReturn) return undefined; return function () { note("return"); if (o.throwReturn) throw new SyntaxError("close"); if (o.badReturn) return 5; return {}; }; } }; }
function drain(w) { var out = []; for (;;) { var r = w.next(); note("|" + str(r)); if (r.done) break; out.push(r.value); } note("|" + str(w.next())); note("|" + str(w.return())); return out; }
for (var u of [undefined, "only-full", "allow-partial"]) for (var size of [1, 2, 3, 4294967295]) for (var n of [0, 1, 2, 4]) show(u + " size " + size + " of " + n, () => drain(it(n).windows(size, u)));
for (var bad of [undefined, null, "2", true, {}, 1n, NaN, Infinity, 1.5, 0, -1, 4294967296, -0]) {
  show("size " + String(bad), () => it(3).windows(bad, "nope"));
  show("size closing throws " + String(bad), () => it(3, { throwReturn: true }).windows(bad));
}
show("size no coercion", () => it(3).windows({ valueOf() { note("valueOf"); return 2; } }));
for (var bad of [null, "", "Only-full", 1, {}, new String("only-full"), { toString() { note("toString"); return "only-full"; } }]) show("undersized " + str(bad), () => it(3, { badReturn: true }).windows(2, bad));
for (var self of [undefined, null, 1, "ab"]) show("this " + String(self), () => Iterator.prototype.windows.call(self, 0));
for (var fail of ["throwAt", "throwDone", "throwValue", "badAt"]) for (var at of [0, 2]) show(fail + " " + at, () => { var w = it(4, { [fail]: at }).windows(2); try { return drain(w); } finally { note("after " + str(w.next())); } });
for (var o of [{}, { noReturn: true }, { throwReturn: true }, { badReturn: true }]) {
  show("return before next " + str(o), () => { var w = it(3, o).windows(2); try { return w.return(); } finally { note("|" + str(w.next())); note("|" + str(w.return())); } });
  show("return while suspended " + str(o), () => { var w = it(3, o).windows(2); w.next(); note("--"); try { return w.return(); } finally { note("|" + str(w.next())); } });
  show("return after partial " + str(o), () => { var w = it(1, o).windows(2, "allow-partial"); note("|" + str(w.next())); note("|" + str(w.return())); return w.next(); });
}
for (var when of ["next", "return"]) for (var call of ["next", "return"]) show("reentrant " + call + " during " + when, () => {
  var w; function probe() { try { note("inner " + str(w[call]())); } catch (e) { note(e.constructor.name + ": " + e.message); } }
  w = Iterator.prototype.windows.call({ next() { if (when === "next") probe(); return { done: false, value: 1 }; }, return() { if (when === "return") probe(); return {}; } }, 1);
  var first = w.next(); return when === "next" ? first : w.return(); });
show("fresh copies", () => { var w = [1, 2, 3].values().windows(2); var a = w.next().value; a[1] = 99; var b = w.next().value; return [a, b, a !== b, Object.getPrototypeOf(b) === Array.prototype]; });
show("shape", () => { var f = Iterator.prototype.windows; return [f.name, f.length, Object.keys(Iterator.prototype), Object.getOwnPropertyDescriptor(Iterator.prototype, "windows").writable, Object.prototype.toString.call([].values().windows(1)), String(f).replace(/\s+/g, " ")]; });
show("chain", () => [1, 2, 3, 4, 5].values().windows(2).map(p => p[0] * p[1]).filter(x => x > 2).toArray());
show("realm", () => { var other = $.createRealm().global; var w = other.Iterator.prototype.windows.call([1, 2].values(), 2); var r = w.next(); return [r instanceof other.Object, r.value instanceof other.Array, w instanceof other.Iterator]; });
show("gc", () => { var i = 0; var w = Iterator.prototype.windows.call({ next() { gc(); return i < 8 ? { done: false, value: { id: i++ } } : { done: true }; }, return() { gc(); return {}; } }, 3); var out = []; for (var v of w) { gc(); out.push(v.map(x => x.id)); } var y = [{ a: 1 }].values().windows(5, "allow-partial"); gc(); out.push(y.next().value); return out; });
