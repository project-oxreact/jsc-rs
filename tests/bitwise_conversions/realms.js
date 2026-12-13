function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var other = createGlobalObject();
function all(a, b) { return [a & b, a | b, a ^ b, a << b, a >> b, a >>> b].join(); }
show("foreign hook", function () { var o = other.eval("({valueOf: function () { return 6; }})"); return all(o, 3) + " " + all(12, o) + " " + all(o, o) + " " + ~o; });
show("foreign and local hooks", function () { var o = other.eval("({valueOf: function () { return 6; }})"); return all(o, {valueOf: function () { return 4; }}); });
show("foreign array", function () { var a = new other.Array(8); return all(a, 2) + " " + ~a; });
show("foreign wrappers", function () { return all(new other.Number(4), 2) + " " + all(new other.String("6"), 3) + " " + (other.Object(9n) & 3n) + " " + ~other.Object(9n); });
show("foreign bigint hook", function () { var o = other.eval("({valueOf: function () { return 9n; }})"); return [o & 1n, o | o, o ^ 3n, o << 2n, o >> 1n, ~o].join(); });
show("foreign bigint mix", function () { var o = other.eval("({valueOf: function () { return 9n; }})"); try { return o | 1; } catch (e) { return (e instanceof TypeError) + " " + (e instanceof other.TypeError) + " " + e.message; } });
show("foreign hook throws", function () { var o = other.eval("({valueOf: function () { throw new RangeError('far'); }})"); try { return o << 1; } catch (e) { return (e instanceof other.RangeError) + " " + (e instanceof RangeError) + " " + e.message; } });
show("foreign hook throws for not", function () { var o = other.eval("({valueOf: function () { throw new RangeError('far'); }})"); try { return ~o; } catch (e) { return (e instanceof other.RangeError) + " " + (e instanceof RangeError) + " " + e.message; } });
show("foreign hook is not callable", function () { var o = other.eval("({valueOf: 1, toString: 2})"); try { return o >> 1; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign toPrimitive returns an object", function () { var o = other.eval("({[Symbol.toPrimitive]: function () { return {}; }})"); try { return o >>> 1; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign symbol", function () { var o = other.eval("({valueOf: function () { return Symbol(); }})"); try { return o ^ 1; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign symbol for not", function () { var o = other.eval("({valueOf: function () { return Symbol(); }})"); try { return ~o; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign proto hook", function () { other.Object.prototype.valueOf = function () { return 7; }; var o = new other.Object(); return all(o, 2) + " " + ~o; });
show("local error from a foreign hook", function () { var o = other.eval("({valueOf: function () { return 1; }})"); function f() { try { return Symbol() & o; } catch (e) { return (e instanceof TypeError) + " " + (e instanceof other.TypeError); } } return f(); });
