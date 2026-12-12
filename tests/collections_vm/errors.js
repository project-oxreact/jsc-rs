function r(f) { return f; }
try { Map(); } catch (e) { print(e.name + ": " + e.message); }
try { Set(); } catch (e) { print(e.name + ": " + e.message); }
try { new Map(5); } catch (e) { print(e.name + ": " + e.message); }
try { new Set(true); } catch (e) { print(e.name + ": " + e.message); }
try { new Map([1]); } catch (e) { print(e.name + ": " + e.message); }
try { new Map(["ab"]); } catch (e) { print(e.name + ": " + e.message); }
try { new Map("ab"); } catch (e) { print(e.name + ": " + e.message); }
try { new Map([null]); } catch (e) { print(e.name + ": " + e.message); }
try { new Map(new Set([1])); } catch (e) { print(e.name + ": " + e.message); }
try { new Map({}); } catch (e) { print(e.name + ": " + e.message); }
try { new Set({}); } catch (e) { print(e.name + ": " + e.message); }
try { new Set({length: 1, 0: 1}); } catch (e) { print(e.name + ": " + e.message); }
try { new Set().get(1); } catch (e) { print(e.name + ": " + e.message); }
try { new Set().set(1, 2); } catch (e) { print(e.name + ": " + e.message); }
try { new Map().add(1); } catch (e) { print(e.name + ": " + e.message); }
try { ({}).get(1); } catch (e) { print(e.name + ": " + e.message); }
try { ({}).has(1); } catch (e) { print(e.name + ": " + e.message); }
try { var u; u.get(1); } catch (e) { print(e.name + ": " + e.message); }
try { var n = null; n.has(1); } catch (e) { print(e.name + ": " + e.message); }
try { [].set(1,2); } catch (e) { print(e.name + ": " + e.message); }
try { "x".get(1); } catch (e) { print(e.name + ": " + e.message); }
try { (5).delete(1); } catch (e) { print(e.name + ": " + e.message); }
try { var skipped = 0; var z; z.set(skipped = 1, 2); } catch (e) { print(e.name + ": " + e.message, skipped); }
var proto = Object.getPrototypeOf(new Map());
try { print(proto.size); } catch (e) { print(e.name + ": " + e.message); }
var sproto = Object.getPrototypeOf(new Set());
try { print(sproto.size); } catch (e) { print(e.name + ": " + e.message); }
print(proto === Object.getPrototypeOf(new Map()), proto === sproto, Object.getPrototypeOf(proto) === Object.getPrototypeOf({}));
var q = new Map(); q.size = 4; print(q.size);
function strictSize() { "use strict"; var x = new Map(); x.size = 4; return x.size; }
try { print(strictSize()); } catch (e) { print(e.name + ": " + e.message); }
function strictSetSize() { "use strict"; var x = new Set(); x.size = 4; return x.size; }
try { print(strictSetSize()); } catch (e) { print(e.name + ": " + e.message); }
var shadow = {get: 1}; print(typeof shadow.get);
var fz = Object.freeze(new Map()); fz.set(1, 2); print(fz.size, Object.isFrozen(fz));
