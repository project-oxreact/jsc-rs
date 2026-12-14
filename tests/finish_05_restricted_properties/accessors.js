function show(label, f) { try { print(label, String(f())); } catch (e) { print(label, "THROW", e.constructor.name, e.message); } }
var fns = {
 arrow: () => {}, strictfn: (function(){"use strict"; return function(){};})(), sloppy: function(){},
 method: ({m(){}}).m, klass: class {}, gen: function*(){}, asy: async function(){}, asyarrow: async()=>{}, asygen: async function*(){},
 bound: (function(){}).bind(null), boundArrow: (()=>{}).bind(null), native: Math.max, getter: Object.getOwnPropertyDescriptor({get a(){return 1}}, "a").get,
 ctorF: new Function("return 1"), strictCtor: new Function("'use strict'; return 1"), Ctor: Function, proxyArrow: new Proxy(()=>{}, {}), proxySloppy: new Proxy(function(){}, {})
};
var saved = Object.getOwnPropertyDescriptors(Function.prototype);
// Reading a sloppy function walks the live stack, which the port refuses.
for (var k in fns) {
  var f = fns[k];
  for (var p of ["caller","arguments"]) {
    if (!((k === "sloppy" || k === "ctorF") && p in Function.prototype)) show(k+"."+p+" get", () => f[p]);
    show(k+"."+p+" set", () => { f[p] = 5; return "ok"; });
    show(k+"."+p+" strictset", () => { "use strict"; f[p] = 5; return "ok"; });
    show(k+"."+p+" own", () => { var d = Object.getOwnPropertyDescriptor(f, p); return d === undefined ? "none" : JSON.stringify(Object.keys(d)) + " " + d.enumerable + " " + d.configurable + " " + d.writable + " " + d.value; });
    show(k+"."+p+" in", () => (p in f) + " " + f.hasOwnProperty(p));
    show(k+"."+p+" delete", () => delete f[p]);
    if (p in saved && !(p in Function.prototype)) Object.defineProperty(Function.prototype, p, saved[p]);
  }
  show(k+" names", () => Object.getOwnPropertyNames(f).join(","));
}
var fp = Function.prototype;
show("FP names", () => Object.getOwnPropertyNames(fp).join(","));
for (var p of ["caller","arguments"]) {
  var d = Object.getOwnPropertyDescriptor(fp, p);
  print(p, d.enumerable, d.configurable, typeof d.get, typeof d.set, d.get === d.set, d.get.name === "", d.get.length, d.set.length);
  show("desc fn", () => [d.get.toString(), Object.getOwnPropertyNames(d.get).join(","), Object.isExtensible(d.get), Object.isFrozen(d.get), JSON.stringify(Object.getOwnPropertyDescriptor(d.get, "name")), JSON.stringify(Object.getOwnPropertyDescriptor(d.get, "length"))].join("|"));
  show("get call undefined", () => d.get.call(undefined));
  show("get call arrow", () => d.get.call(()=>{}));
  show("get call obj", () => d.get.call({}));
  show("set call sloppy", () => d.set.call(function(){}, 1));
}
var a = Object.getOwnPropertyDescriptor(fp, "caller"), b = Object.getOwnPropertyDescriptor(fp, "arguments");
print("same", a.get === b.get, a.get === a.set);
var args = (function(){"use strict"; return arguments})();
var c = Object.getOwnPropertyDescriptor(args, "callee");
print("callee", c.get === a.get, c.get === c.set, c.enumerable, c.configurable);
show("callee get", () => args.callee);
show("ownKeys FP", () => Reflect.ownKeys(fp).map(String).join(","));
show("sloppy inherit obj", () => { var o = Object.create(()=>{}); return o.caller; });
show("class static caller", () => { class C { static caller(){return 1} } return typeof C.caller + " " + JSON.stringify(Object.getOwnPropertyNames(C)); });
show("define on arrow", () => { var f = ()=>{}; Object.defineProperty(f, "caller", {value: 3, configurable: true}); return f.caller; });
show("instance", () => { var f = ()=>{}; try { f.caller } catch (e) { return e instanceof TypeError } });
show("Reflect.get", () => Reflect.get(()=>{}, "caller"));
show("destructure", () => { var {caller} = ()=>{}; return caller; });
show("optional", () => (()=>{})?.["arguments"]);
