// Well-known symbols: stable identity, descriptions, keyFor and the registry,
// as property keys, and when `Symbol` is shadowed.
var names = ["asyncIterator","hasInstance","isConcatSpreadable","iterator","match","matchAll","replace","search","species","split","toPrimitive","toStringTag","unscopables","dispose","asyncDispose"];
print(typeof Symbol.iterator, Symbol.iterator.toString(), Symbol.iterator.description, Symbol.keyFor(Symbol.iterator), Symbol.iterator === Symbol.iterator, Symbol.iterator == Symbol.iterator);
print(Symbol.iterator === Symbol.for("Symbol.iterator"), Symbol.iterator === Symbol("Symbol.iterator"), Symbol.iterator !== Symbol.asyncIterator, Symbol["iterator"] === Symbol.iterator);
print(String(Symbol.toStringTag), Symbol.toStringTag.description, Symbol.hasInstance.toString(), Symbol.dispose.description, Symbol.asyncDispose.toString());
var all = [Symbol.asyncIterator, Symbol.hasInstance, Symbol.isConcatSpreadable, Symbol.iterator, Symbol.match, Symbol.matchAll, Symbol.replace, Symbol.search, Symbol.species, Symbol.split, Symbol.toPrimitive, Symbol.toStringTag, Symbol.unscopables, Symbol.dispose, Symbol.asyncDispose];
print(new Set(all).size, all.length, all[3].description, all[14].description);
var o = {}; o[Symbol.iterator] = 1; o[Symbol.toStringTag] = "T"; var lit = {[Symbol.iterator]: 2, [Symbol.hasInstance]: 3};
print(o[Symbol.iterator], o[Symbol.toStringTag], lit[Symbol.iterator], lit[Symbol.hasInstance], Symbol.iterator in o, Symbol.species in o, Symbol.iterator in lit);
var k = Object.getOwnPropertySymbols(lit); print(k.length, k[0] === Symbol.iterator, k[1] === Symbol.hasInstance, k[0].toString(), Reflect.ownKeys(lit).length);
print(Object.getOwnPropertyDescriptor(lit, Symbol.iterator).value, Object.getOwnPropertyDescriptor(lit, Symbol.iterator).enumerable, Object.keys(lit).length, JSON.stringify(lit));
var m = new Map([[Symbol.iterator, "iter"]]); print(m.get(Symbol.iterator), m.has(Symbol.toStringTag), new Set([Symbol.iterator, Symbol.iterator]).size);
function f(Symbol) { return Symbol.iterator; } print(f({iterator: "mine"}));
(function () { var Symbol = {iterator: "shadow"}; print(Symbol.iterator, Symbol["iterator"]); })();
try { print(Symbol.iterator + ""); } catch (e) { print(e.message); }
try { print(`${Symbol.iterator}`); } catch (e) { print(e.message); }
try { print(+Symbol.toPrimitive); } catch (e) { print(e.message); }
print(Symbol.keyFor(Symbol.for("Symbol.iterator")), Symbol.for("Symbol.iterator").description);
