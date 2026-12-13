// Well-known symbols under allocation pressure: they stay the same symbols,
// and the properties keyed by them stay on the built-in prototypes.
function churn(n) {
  var last;
  for (var i = 0; i < n; i++) last = {i: i, list: [i], sym: Symbol("churn" + i)};
  return last;
}
var held = [Symbol.iterator, Symbol.toStringTag, Symbol.hasInstance, Symbol.asyncDispose];
var keyed = {}; keyed[Symbol.iterator] = "iter"; keyed[Symbol.toPrimitive] = "prim";
var map = new Map([[1, "a"], [2, "b"]]), set = new Set([3, 4]);
churn(40000);
print(held[0] === Symbol.iterator, held[1] === Symbol.toStringTag, held[2] === Symbol.hasInstance,
      held[3] === Symbol.asyncDispose, held[0].description, held[3].toString());
print(keyed[Symbol.iterator], keyed[Symbol.toPrimitive], Object.getOwnPropertySymbols(keyed)[0] === Symbol.iterator);
print(String(map), String(set), map[Symbol.toStringTag], typeof set[Symbol.iterator],
      Object.getOwnPropertySymbols(Map.prototype).length, Object.getOwnPropertySymbols(Set.prototype).length);
var total = 0;
for (var round = 0; round < 300; round++) {
  var m = new Map([[round, 1]]);
  for (var e of m) total += e[0] + e[1];
  for (var v of new Set([round])) total += v;
  total += (Symbol.iterator in m) ? 1 : 0;
}
print(total);
churn(40000);
print(Symbol.iterator === held[0], Symbol.keyFor(Symbol.iterator), [...map].length, [...set].length);
