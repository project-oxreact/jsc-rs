function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var other = createGlobalObject();
function all(a) { var x = a, y = a; return [+a, -a, x++, ++y].join(); }
show("foreign hook", function () { var o = other.eval("({valueOf: function () { return 6; }})"); return all(o); });
show("foreign array", function () { return all(new other.Array(8)); });
show("foreign wrappers", function () { return all(new other.Number(4)) + " " + all(new other.String("6")) + " " + (-other.Object(9n)); });
show("foreign bigint hook", function () { var o = other.eval("({valueOf: function () { return 9n; }})"); var p = other.eval("({valueOf: function () { return 9n; }})"); return [-o, p++, p].join(); });
show("foreign bigint for plus", function () { var o = other.eval("({valueOf: function () { return 9n; }})"); try { return +o; } catch (e) { return (e instanceof TypeError) + " " + (e instanceof other.TypeError) + " " + e.message; } });
show("foreign hook throws", function () { var o = other.eval("({valueOf: function () { throw new RangeError('far'); }})"); try { return -o; } catch (e) { return (e instanceof other.RangeError) + " " + (e instanceof RangeError) + " " + e.message; } });
show("foreign hook throws for update", function () { var o = other.eval("({valueOf: function () { throw new RangeError('far'); }})"); try { o++; } catch (e) { return (e instanceof other.RangeError) + " " + (e instanceof RangeError) + " " + e.message; } });
show("foreign hook is not callable", function () { var o = other.eval("({valueOf: 1, toString: 2})"); try { return -o; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign toPrimitive returns an object", function () { var o = other.eval("({[Symbol.toPrimitive]: function () { return {}; }})"); try { return +o; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign symbol", function () { var o = other.eval("({valueOf: function () { return Symbol(); }})"); try { return -o; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign symbol for update", function () { var o = other.eval("({valueOf: function () { return Symbol(); }})"); try { o--; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign proto hook", function () { other.Object.prototype.valueOf = function () { return 7; }; var o = new other.Object(); return all(o); });
show("foreign member update", function () { var o = other.eval("({a: {valueOf: function () { return 3; }}})"); var r = o.a++; return r + " " + o.a + " " + other.eval("0"); });
show("foreign setter", function () { var o = other.eval("({get p() { return {valueOf: function () { return 3; }}; }, set p(v) { this.seen = typeof v; }})"); o.p++; return o.seen; });
