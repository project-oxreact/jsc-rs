function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
var other = createGlobalObject();
show("foreign error text", function () { var e = new other.TypeError("m"); return (e == "TypeError: m") + " " + (e != "TypeError: m") + " " + ("TypeError: m" == e); });
show("foreign error", function () { var e = new other.Error("m"); return (e == "Error: m") + " " + (e != "Error: m") + " " + (e == e) + " " + (e == new Error("m")); });
show("foreign object hook", function () { var o = other.eval("({valueOf: function () { return 3; }})"); return (o == 3) + " " + (3 != o) + " " + (o + 1); });
show("foreign array", function () { var a = new other.Array(1, 2); return (a == "1,2") + " " + (a == a); });
show("foreign hook throws", function () { var o = other.eval("({valueOf: function () { throw new RangeError('far'); }})"); try { return o == 1; } catch (e) { return (e instanceof other.RangeError) + " " + (e instanceof RangeError) + " " + e.message; } });
show("foreign hook throws caught", function () { var o = other.eval("({valueOf: function () { null.y; }})"); try { return o == 1; } catch (e) { return (e instanceof other.TypeError) + " " + (e instanceof TypeError); } });
show("foreign wrapper", function () { return (new other.Number(4) == 4) + " " + (new other.String("s") == "s") + " " + (other.Object(Symbol.iterator) == Symbol.iterator); });
show("foreign proto hook", function () { other.Object.prototype.valueOf = function () { return 77; }; var o = new other.Object(); return (o == 77); });
show("json cyclic", function () { var a = []; a[0] = a; try { JSON.stringify(a); } catch (e) { return (e == "TypeError: JSON.stringify cannot serialize cyclic structures.") + " " + (e != "TypeError: JSON.stringify cannot serialize cyclic structures.") + " " + (e instanceof TypeError); } });
show("parse error", function () { try { JSON.parse("{"); } catch (e) { return (e == "SyntaxError: JSON Parse error: Expected '}'") + " " + e.name; } });
