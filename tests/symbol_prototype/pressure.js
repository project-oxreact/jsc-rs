// Wrappers keep their symbol alive and stay distinct under allocation
// pressure, and Symbol.prototype keeps its members.
function churn(n) {
  var last;
  for (var i = 0; i < n; i++) last = {i: i, list: [i], sym: Symbol("churn" + i), w: Object(Symbol("w" + i))};
  return last;
}
var s = Symbol("kept");
var held = [Object(s), Object(Symbol("only")), Object(Symbol.iterator)];
var table = {}; table[Object(s)] = "by wrapper";
churn(40000);
print(held[0].valueOf() === s, held[0].description, held[1].description, held[1].toString(), held[2].valueOf() === Symbol.iterator);
print(table[s], Object.getOwnPropertySymbols(table)[0] === s, held[0] === held[0], held[0] == s);
print(Symbol.prototype.toString.call(held[1]), Object.getOwnPropertyNames(Symbol.prototype).join());
var total = 0;
for (var round = 0; round < 300; round++) {
  var wrapper = Object(Symbol("r" + round));
  total += wrapper.description.length + (wrapper.valueOf() === wrapper.valueOf() ? 1 : 0);
  total += (Object(s) == s) ? 1 : 0;
}
print(total);
churn(40000);
print(held[1].description, held[0].valueOf() === s, Symbol.prototype.constructor === Symbol);
