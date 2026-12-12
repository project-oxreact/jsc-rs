// Symbols under allocation pressure: whatever holds a symbol keeps it, with
// its description and registry key, and what does not is reclaimed.
function churn(n) {
  var last;
  for (var i = 0; i < n; i++) last = {i: i, list: [i, "s" + i], sym: Symbol("churn" + i)};
  return last;
}

// Held by a register, an array, an object value, a closure and a Map.
var inRegister = Symbol("register");
var inArray = [Symbol("array")];
var inObject = {value: Symbol("object")};
var inClosure = (function () { var s = Symbol("closure"); return function () { return s; }; })();
var inMap = new Map(); inMap.set("k", Symbol("map value"));
var inSet = new Set([Symbol("set member")]);
churn(40000);
print(inRegister.description, inArray[0].description, inObject.value.description,
      inClosure().description, inMap.get("k").description, inSet.values().next().value.description);

// Held only as a Map or Set key, or only as a property key.
var keyed = new Map(); var member = new Set(); var named = {};
for (var i = 0; i < 20; i++) {
  keyed.set(Symbol("map key " + i), i);
  member.add(Symbol("set key " + i));
  named[Symbol("property " + i)] = i;
}
churn(40000);
var total = 0, labels = [];
for (var e of keyed) { total += e[1]; if (e[1] % 7 === 0) labels.push(e[0].description); }
print(total, labels.join("|"), keyed.size, member.size);
var last = null; for (var s of member) last = s; print(last.description);
var found = Object.getOwnPropertySymbols(named);
var sum = 0; for (var i = 0; i < found.length; i++) sum += named[found[i]];
print(found.length, sum, found[3].description, found[19].description);

// Deleting the property, or dropping the object, releases the symbol.
for (var round = 0; round < 6; round++) {
  var temp = {};
  for (var i = 0; i < 2000; i++) temp[Symbol("temp" + i)] = i;
  for (var i = 0; i < 2000; i++) { var only = Object.getOwnPropertySymbols(temp)[0]; if (only === undefined) break; delete temp[only]; if (i > 40) break; }
  churn(3000);
}
print("rounds done");

// The registry: identical while held, equal and re-made when it was not.
var held = Symbol.for("held"); churn(40000);
print(held === Symbol.for("held"), Symbol.keyFor(held), Symbol.for("held").description);
for (var i = 0; i < 3000; i++) Symbol.for("transient" + i);
churn(20000);
var again = Symbol.for("transient7"); print(again.description, Symbol.keyFor(again), again === Symbol.for("transient7"));
var table = {}; for (var i = 0; i < 100; i++) table[Symbol.for("reg" + i)] = i;
churn(40000);
var viaKey = 0; for (var i = 0; i < 100; i++) viaKey += table[Symbol.for("reg" + i)];
print(viaKey, Object.getOwnPropertySymbols(table).length, Symbol.keyFor(Object.getOwnPropertySymbols(table)[99]));

// Many live symbols at once.
var all = []; for (var i = 0; i < 5000; i++) all.push(Symbol("n" + i));
churn(20000);
var distinct = new Set(all); var ok = 0;
for (var i = 0; i < all.length; i++) if (all[i].description === "n" + i && distinct.has(all[i])) ok++;
print(all.length, distinct.size, ok);
