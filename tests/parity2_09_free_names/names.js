// Names no script declares are looked up when they are used, as the engine does: a path that
// is never taken costs nothing, one that is taken is a ReferenceError a script can catch, and a
// property made by the script in between is found.
function show(f) { try { print(String(f())); } catch (e) { print(e.name + ": " + e.message); } }
function unused() { throw new HelperError("never called"); }
function reads() { return missingValue + 1; }
function calls() { return missingFunction(1, 2); }
function constructs() { return new MissingClass(1); }
show(reads);
show(calls);
show(constructs);
show(function () { return typeof missingType; });
show(function () { return missingType === undefined; });
globalThis.late = 41;
function later() { return late + 1; }
show(later);
Object.defineProperty(globalThis, "accessor", { get() { return "got"; }, configurable: true });
function viaAccessor() { return accessor; }
show(viaAccessor);
globalThis.helper = function (a) { return a * 2; };
function viaHelper() { return helper(21); }
show(viaHelper);
globalThis.Klass = class { constructor(x) { this.x = x; } };
function viaKlass() { return new Klass(5).x; }
show(viaKlass);
show(function () { try { return neverThere; } catch (e) { return "caught " + e.name; } });
show(function () { return (() => alsoMissing)(); });
// A method of an object literal, and the top level of the script itself.
var holder = { valueOf: function () { throw new PoisonError("poisoned"); } };
show(function () { return holder.valueOf(); });
try { topLevelMissing; } catch (e) { print(e.name + ": " + e.message); }
try { topLevelMissingCall(1); } catch (e) { print(e.name + ": " + e.message); }
try { new TopLevelMissingClass(); } catch (e) { print(e.name + ": " + e.message); }
print(typeof topLevelMissingType);
