// Sloppy direct eval declares into the function whose source holds it, and
// only there. Each line prints what the pinned shell prints.
var x = "global";
function none() { return x; }
function plain() { eval("var x = 'local'"); return x; }
print(plain(), none(), x);

function nestedEval() {
    function inner() { eval("var x = 'inner'"); return x; }
    return inner() + " " + x;
}
print(nestedEval(), x);

function outerDeclares() {
    function reads() { return x; }
    var before = reads();
    eval("var x = 'outer'");
    return before + " " + reads() + " " + x;
}
print(outerDeclares(), x);

function sibling() { eval("var y = 1"); }
function looks() { return typeof y; }
sibling();
print(looks(), typeof y);

var arrows = () => { eval("var x = 'arrow'"); return x; };
print(arrows(), x);

function inArrow() { var f = () => eval("var z = 2"); f(); return typeof z; }
print(inArrow(), typeof z);

function inParameter(a = eval("var x = 'param'"), b = () => x) { return b() + " " + x; }
print(inParameter(), x);

var object = {
    method() { eval("var x = 'method'"); return x; },
    get value() { eval("var x = 'getter'"); return x; },
    set value(v) { eval("var x = v"); print(x); },
    ["computed" + 1]() { eval("var x = 'computed'"); return x; },
    quiet() { return x; },
};
print(object.method(), object.value, object.computed1(), object.quiet(), x);
object.value = "setter";

function computedKey() {
    var o = { [eval("var x = 'key'")]: 1 };
    return x + " " + Object.keys(o);
}
print(computedKey(), x);

function* generator() { eval("var x = 'generator'"); yield x; yield x; }
var g = generator();
print(g.next().value, g.next().value, x);

async function asynchronous() { eval("var x = 'async'"); await 0; print(x); }
asynchronous();

class C {
    constructor() { this.seen = x; }
    static read() { return x; }
}
print(new C().seen, C.read());

function deleted() { eval("var x = 'gone'"); var had = x; delete x; return had + " " + x; }
print(deleted(), x);

function withObject() {
    with ({ q: 1 }) { eval("var x = q"); }
    return x;
}
print(withObject(), x);

var made = Function("eval('var x = 3'); return x");
print(made(), x);
print(eval("(function () { eval('var x = 4'); return x })()"), eval("(function () { return x })()"));

// Writes and reads of globals from functions next to an eval-using one.
var count = 0;
function bump() { count++; }
function other() { eval("var count = 100"); count++; return count; }
for (var i = 0; i < 3; i++) bump();
print(other(), count);

// Chains of jumps: nested branches and loops whose ends meet.
var trail = "";
for (var j = 0; j < 6; j++) {
    if (j % 2) {
        if (j % 3) trail += "a"; else trail += "b";
    } else {
        if (j > 1) { trail += "c"; continue; } else trail += "d";
    }
}
var k = 0;
while (k < 4) { switch (k++) { case 0: trail += "0"; break; case 1: break; default: if (k) trail += k; else trail += "-"; } }
outer: for (var m = 0; m < 3; m++) for (var n = 0; n < 3; n++) { if (n > m) continue outer; trail += m + "" + n + ","; }
var t = 0;
do { try { if (t % 2) t += 1; else t += 3; } finally { trail += "f"; } } while (t < 9);
print(trail, k, t);
