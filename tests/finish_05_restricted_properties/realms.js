function show(label, f) { try { print(label, String(f())); } catch (e) { print(label, "THROW", e.constructor.name, e.message); } }
var F = Function.prototype;
show("same across calls", () => [Object.getOwnPropertyDescriptor(F,"caller").get === Object.getOwnPropertyDescriptor(F,"caller").get, Object.getOwnPropertyDescriptor(F,"caller").set === Object.getOwnPropertyDescriptor(F,"caller").set, Object.getOwnPropertyDescriptors(F).caller.get === Object.getOwnPropertyDescriptor(F,"caller").get].join());
show("values", () => Object.values(Object.getOwnPropertyDescriptor(F,"caller").get).length);
show("get.caller", () => Object.getOwnPropertyDescriptor(F,"caller").get.caller);
function outer(){ return inner(); } function inner(){ return inner.caller; }
show("sloppy set", () => { function q(){} q.caller = 5; q.arguments = 6; return Object.getOwnPropertyNames(q).join(); });
show("sloppy strict set", () => { "use strict"; var q = Function("a", "return a"); q.caller = 5; return "ok"; });
show("strict nested in sloppy", () => { function o(){ return function(){ "use strict"; }; } return o().caller; });
show("class-body function", () => { class C { m(){ return function(){}; } } return new C().m().caller; });
show("eval strict", () => eval("'use strict'; (function(){})").caller);
show("generator method", () => ({*g(){}}).g.arguments);
show("cross realm", () => { var other = $.createRealm().global; var g = Object.getOwnPropertyDescriptor(other.Function.prototype, "caller").get; var out = []; try { g.call({}) } catch (e) { out.push(e instanceof other.TypeError, e instanceof TypeError) } try { (()=>{}).caller } catch (e) { out.push(e instanceof TypeError) } var t = (function(){ "use strict"; return arguments })(); var u = other.eval("(function(){ 'use strict'; return arguments })()"); var th = o => Object.getOwnPropertyDescriptor(o, "callee").get; out.push(th(t) === th(t), th(t) === th(u), th(t) === th((function(){ "use strict"; return arguments })())); return out.join(); });
show("thrower", () => { var g = Object.getOwnPropertyDescriptor((function(){ "use strict"; return arguments })(), "callee").get; return [g.name === "", g.length, Object.isFrozen(g), Object.getOwnPropertyNames(g).join(), Object.getPrototypeOf(g) === F, String(g).replace(/\s+/g, " "), JSON.stringify(Object.getOwnPropertyDescriptor(g, "length"))].join("|"); });
show("thrower call", () => Object.getOwnPropertyDescriptor((function(){ "use strict"; return arguments })(), "callee").get.call(1));
show("new getter", () => new (Object.getOwnPropertyDescriptor(F, "caller").get)());
show("accessor strings", () => ["caller","arguments"].map(k => { var d = Object.getOwnPropertyDescriptor(F, k); return String(d.get).replace(/\s+/g," ") + "/" + String(d.set).replace(/\s+/g," "); }).join(";"));
show("class extends", () => { class A {} class B extends A {} return B.caller; });
show("Object.create(fn)", () => Object.create(function(){}).caller);
show("Function.__proto__", () => Function.caller);
show("Array.caller", () => Array.caller);
show("key order", () => Reflect.ownKeys(F).map(String).join());
