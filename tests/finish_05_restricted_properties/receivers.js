function show(label, f) { try { print(label, String(f())); } catch (e) { print(label, "THROW", e.constructor.name, e.message); } }
show("FP own", () => Reflect.ownKeys(Function.prototype).map(String).join(","));
var args = (function(){"use strict"; return arguments})();
var c = Object.getOwnPropertyDescriptor(args, "callee");
show("callee keys", () => Object.keys(c).join()+" "+c.enumerable+" "+c.configurable+" "+(c.get===c.set)+" "+c.get.length);
show("callee get", () => args.callee);
show("callee set", () => { args.callee = 1; return "ok"; });
var F = Function.prototype;
show("FP desc caller", () => { var d = Object.getOwnPropertyDescriptor(F, "caller"); return [typeof d.get, typeof d.set, d.get === d.set, d.get === c.get, d.get.name, d.get.length, d.set.name, d.set.length, d.get.toString(), Object.getOwnPropertyNames(d.get).join(), Object.isExtensible(d.get), Object.getPrototypeOf(d.get) === F].join("|") });
show("FP desc args", () => { var d = Object.getOwnPropertyDescriptor(F, "arguments"); var e = Object.getOwnPropertyDescriptor(F, "caller"); return [d.get === e.get, d.set === e.set, d.get === d.set].join("|") });
var d = Object.getOwnPropertyDescriptor(F, "caller"), a = Object.getOwnPropertyDescriptor(F, "arguments");
if (d && d.get) {
 for (var [n, fn] of [["cg", d.get], ["cs", d.set], ["ag", a.get], ["as", a.set]]) {
  for (var [m, t] of [["undef", undefined], ["sloppy", function(){}], ["arrow", ()=>{}], ["obj", {}], ["strict", (function(){"use strict"; return function(){}})()], ["bound", (function(){}).bind()], ["num", 1], ["FP", F], ["native", Math.max], ["klass", class{}], ["ctorF", Function("")]])
   if (!(n[1] === "g" && (m === "sloppy" || m === "ctorF"))) show(n+" "+m, () => fn.call(t, 1));
 }
}
