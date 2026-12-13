function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var other = createGlobalObject();
function all(a, b) { return [a < b, a <= b, a > b, a >= b].join(); }
show("foreign hook", function () { var o = other.eval("({valueOf: function () { return 3; }})"); return all(o, 3) + " " + all(2, o) + " " + all(o, o); });
show("foreign and local hooks", function () { var o = other.eval("({valueOf: function () { return 3; }})"); return all(o, {valueOf: function () { return 4; }}); });
show("foreign array", function () { var a = new other.Array(1, 2); return all(a, "1,3") + " " + all(a, a); });
show("foreign wrappers", function () { return all(new other.Number(4), 4) + " " + all(new other.String("s"), "t") + " " + all(other.Object(1n), 2n); });
show("foreign error", function () { return all(new other.Error("m"), "Error: n"); });
show("foreign hook throws", function () { var o = other.eval("({valueOf: function () { throw new RangeError('far'); }})"); try { return o < 1; } catch (e) { return (e instanceof other.RangeError) + " " + (e instanceof RangeError) + " " + e.message; } });
show("foreign hook is not callable", function () { var o = other.eval("({valueOf: 1, toString: 2})"); try { return o < 1; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign toPrimitive returns an object", function () { var o = other.eval("({[Symbol.toPrimitive]: function () { return {}; }})"); try { return o > 1; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign symbol", function () { var o = other.eval("({valueOf: function () { return Symbol(); }})"); try { return o >= 1; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("shared symbol", function () { return all(other.eval("({valueOf: function () { return 1; }})"), Symbol.iterator); });
show("foreign proto hook", function () { other.Object.prototype.valueOf = function () { return 77; }; var o = new other.Object(); return all(o, 78); });
show("local error from a foreign hook", function () { var o = other.eval("({valueOf: function () { return 1; }})"); function f() { try { return Symbol() < o; } catch (e) { return (e instanceof TypeError) + " " + (e instanceof other.TypeError); } } return f(); });
