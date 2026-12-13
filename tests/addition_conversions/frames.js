function show(label, f) { try { print(label, f()); } catch (e) { print(label, e.name + ": " + e.message); } }
show("recursive hook", function () { var o = {valueOf: function () { return o + 1; }}; return o + 1; });
show("recursive template", function () { var o = {toString: function () { return `${o}`; }}; return `${o}`; });
show("recursive caught", function () { var o = {valueOf: function () { return o + 1; }}; try { return o + 1; } catch (e) { return e.name; } });
show("generator", function () { function* g() { var x = yield 1; return x + 1; } var it = g(); it.next(); return it.next({valueOf: function () { return 9; }}).value; });
show("async", function () { var r; (async function () { r = (await 1) + {valueOf: function () { return 2; }}; })(); return typeof r; });
show("in constructor", function () { function C(a) { this.v = a + 1; } return new C({valueOf: function () { return 4; }}).v; });
show("in getter", function () { var o = {get x() { return {valueOf: function () { return 3; }} + 1; }}; return o.x; });
show("in class field", function () { class A { f = {valueOf: function () { return 6; }} + 1; } return new A().f; });
show("in static block", function () { var r; class A { static { r = {valueOf: function () { return 7; }} + 1; } } return r; });
show("hook adds", function () { var n = 0; var o = {valueOf: function () { n = n + 1; return n; }}; return (o + o) + " " + n; });
show("this in hook", function () { var o = {valueOf: function () { return this === o ? 1 : 0; }}; return o + 10; });
show("derived constructor", function () { class B {} class D extends B { constructor() { super(); this.v = {valueOf: function () { return 2; }} + 1; } } return new D().v; });
show("sort comparator", function () { return [3, 1, 2].sort(function (a, b) { return {valueOf: function () { return a; }} + 0 - ({valueOf: function () { return b; }} + 0); }).join(); });
show("map callback", function () { return [1, 2].map(function (x) { return x + {valueOf: function () { return 10; }}; }).join(); });
