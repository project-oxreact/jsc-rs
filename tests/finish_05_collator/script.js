var log = [];
function str(v) { if (Array.isArray(v)) return "[" + v.map(str).join(",") + "]"; if (v !== null && typeof v === "object") return "{" + Object.keys(v).map(k => k + ":" + str(v[k])).join(",") + "}"; return String(v); }
// The message for ToObject(null) differs from the shell's source appendix.
function kind(f) { try { return str(f()); } catch (e) { return e.constructor.name; } }
function show(label, f) { log = []; var r; try { r = str(f()); } catch (e) { r = "THROW " + e.constructor.name + ": " + e.message; } if (log.length) print(label, "=>", r, "| " + log.join(" ")); else print(label, "=>", r); }
var C = Intl.Collator;
var words = ["a", "A", "á", "á", "b", "ae", "ä", "z", "ö", "o", "a-b", "a b", "ab", "a10", "a9", "a2", "", "ch", "h", "ก", "\ud800", "😀", "中", "文"];
var locales = [undefined, "en", "en-US", "de", "de-u-co-phonebk", "sv", "es-u-co-trad", "th", "da", "zh", "zh-TW", "zh-u-co-stroke", "ja", "en-u-kn", "en-u-kn-false", "en-u-kf-upper", "en-u-kf-lower-kn-true", "de-u-co-standard", "de-u-co-search", "xx", "tlh", ["fr-CA", "en"], "en-u-nu-arab"];
for (var l of locales) show("sort " + str(l), () => { var c = new C(l); return [c.resolvedOptions(), words.slice().sort(c.compare)]; });
var options = [{ usage: "search" }, { usage: "search", collation: "phonebk" }, { sensitivity: "base" }, { sensitivity: "accent" }, { sensitivity: "case" }, { sensitivity: "variant" }, { ignorePunctuation: true }, { ignorePunctuation: false }, { numeric: true }, { numeric: 0 }, { numeric: "false" }, { caseFirst: "upper" }, { caseFirst: "lower" }, { caseFirst: "false" }, { collation: "phonebk" }, { collation: "nope" }, { collation: "standard" }, { localeMatcher: "lookup" }, null];
for (var o of options) for (var l of ["de", "th", "en-u-kn-kf-upper"]) show(l + " " + str(o), () => { var c = C(l, o === null ? undefined : o); return [c.resolvedOptions(), words.map(w => c.compare("a", w)), words.slice().sort(c.compare)]; });
for (var k of ["usage", "localeMatcher", "collation", "caseFirst", "sensitivity"]) for (var v of ["x", "", null, "UPPER", "a_b"]) show("bad " + k + " " + v, () => new C("en", { [k]: v }).resolvedOptions());
function traced() { var t = {}; for (let k of ["usage", "localeMatcher", "collation", "numeric", "caseFirst", "sensitivity", "ignorePunctuation"]) Object.defineProperty(t, k, { get() { log.push(k); return { toString() { log.push(k + ".toString"); return { usage: "sort", localeMatcher: "lookup", collation: "emoji", caseFirst: "upper", sensitivity: "base" }[k]; } }; } }); return t; }
show("order", () => new C({ length: 1, get 0() { log.push("locale"); return "en"; } }, traced()).resolvedOptions());
show("new.target first", () => { var F = function () {}.bind(); Object.defineProperty(F, "prototype", { get() { log.push("prototype"); return 1; } }); return Object.getPrototypeOf(Reflect.construct(C, [{ length: 0, get length() { log.push("locales"); return 0; } }], F)) === C.prototype; });
show("subclass", () => { class S extends C {} var s = new S("de"); return [s instanceof S, s instanceof C, s.compare("a", "b")]; });
show("options null", () => kind(() => new C("en", null)));
show("options primitive", () => new C("en", 7).resolvedOptions().usage);
show("prototype pollution", () => { Object.prototype.usage = "search"; try { return new C("en").resolvedOptions().usage; } finally { delete Object.prototype.usage; } });
show("bad locale", () => new C("!"));
show("locales null", () => kind(() => new C(null)));
show("shape", () => [C.name, C.length, Object.getOwnPropertyNames(C), Object.getOwnPropertyNames(C.prototype), String(C.prototype), JSON.stringify(Object.getOwnPropertyDescriptor(C, "prototype"), (k, v) => k === "value" ? "o" : v), JSON.stringify(Object.getOwnPropertyDescriptor(C.prototype, "compare"), (k, v) => typeof v === "function" ? v.name + "/" + v.length : v), C.prototype.resolvedOptions.name, C.supportedLocalesOf.length, typeof C.prototype.constructor]);
show("bound", () => { var c = new C("en"); var f = c.compare; return [f === c.compare, f.name, f.length, Object.getOwnPropertyNames(f), f.call(null, "a", "b"), f("b", "a"), f("a", "a"), f(), f("undefined"), f("a"), new C("en").compare !== f]; });
show("coercion order", () => new C("en").compare({ toString() { log.push("x"); return "a"; } }, { toString() { log.push("y"); return "b"; } }));
show("symbol x", () => new C("en").compare(Symbol(), { toString() { log.push("y"); return "b"; } }));
show("symbol y", () => new C("en").compare({ toString() { log.push("x"); return "a"; } }, Symbol()));
show("numbers", () => [new C("en").compare(10, 9), new C("en", { numeric: true }).compare(10, 9)]);
show("rope", () => { var a = "x".repeat(300) + "a"; var b = "x".repeat(300) + "b"; return new C("en").compare(a, b); });
for (var bad of [undefined, null, 1, {}, C.prototype, Object.create(new C("en")), new Intl.NumberFormat("en")]) {
  show("compare brand", () => Object.getOwnPropertyDescriptor(C.prototype, "compare").get.call(bad));
  show("resolvedOptions brand", () => C.prototype.resolvedOptions.call(bad));
}
for (var list of [undefined, [], "de", ["xx", "de-u-co-phonebk", "zh-TW", "en-US", "tlh"]]) show("supported " + str(list), () => C.supportedLocalesOf(list));
show("supported matcher", () => C.supportedLocalesOf("en", { localeMatcher: "x" }));
show("supported null", () => kind(() => C.supportedLocalesOf("en", null)));
show("realm", () => { var other = $.createRealm().global; var c = new other.Intl.Collator("en"); var made = Reflect.construct(C, ["en"], other.Array); return [c instanceof other.Intl.Collator, c instanceof C, c.compare instanceof other.Function, c.resolvedOptions() instanceof other.Object, Object.getPrototypeOf(made) === C.prototype, C.prototype.resolvedOptions.call(c).locale, other.Intl.Collator.prototype.resolvedOptions.call(new C("de")) instanceof other.Object]; });
show("gc", () => { var kept = []; for (var i = 0; i < 40; i++) { var c = new C(i % 2 ? "sv" : "de"); var f = new C(i % 2 ? "sv" : "de").compare; gc(); kept.push(c.compare("ö", "z"), f("ö", "z")); c.compare.mark = i; gc(); kept.push(c.compare.mark === i); } return kept.slice(-6); });
