var log = [];
var s = {toString() { log.push("s"); return "21"; }}, r = {valueOf() { log.push("r"); return 8; }};
print(parseInt(s, r), parseFloat(s), isNaN({valueOf() { log.push("v"); return 1; }}), isFinite("5"), log.join());
var old = Number.isNaN; Number.isNaN = () => "mine"; print(Number.isNaN(1), isNaN(1)); Number.isNaN = old;
print(parseInt(...["11", 2]), Number.parseInt === parseInt, typeof Number.isFinite, this === undefined);
function parseFloat2(parseInt) { return parseInt("5"); } print(parseFloat2((x) => "param" + x));
try { parseInt(Symbol()); } catch (e) { print(e.name); }
