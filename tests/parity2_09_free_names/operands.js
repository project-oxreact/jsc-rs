var log = [];
function f() { log.push("f"); return 1; }
var r = [];
r.push(delete void 0, delete 0, delete (1+2), delete void typeof +-~! 0, delete f(), delete this, delete (0, f));
var o={p:1}; r.push(delete o.p, delete o["q"], delete [1][0], delete undefinedName);
try { (function(){ import('./x')(1) })() } catch (e) { r.push(e.name) }
try { (function(){ import('./x')(...[]) })() } catch (e) { r.push(e.name) }
print(r.join(), log.join());
