// Strings longer than the host's flat limit of 2^20 code units.
function grow(unit, doublings) {
  var s = unit;
  for (var i = 0; i < doublings; i++) s += s;
  return s;
}
function show(label, value) { print(label + ": " + value); }
function match(label, m) {
  if (m === null) return show(label, m);
  var parts = [];
  for (var i = 0; i < m.length; i++)
    parts.push(m[i] === undefined ? "-" : m[i].length > 12 ? m[i].length + " units" : m[i]);
  show(label, parts.join("|") + " at " + m.index + " of " + m.input.length);
}
var a = grow("a", 20);
var t = a + "bcd" + a;

match("captures", /(b)(c)(?<d>d)/.exec(t));
show("named", /(b)(c)(?<d>d)/.exec(t).groups.d);
show("same input", /bcd/.exec(t).input === t);
show("indices", /b(c)d/d.exec(t).indices.join(";"));
match("long captures", /^(a*)bcd(a*)$/.exec(t));
show("statics", [RegExp.leftContext.length, RegExp.rightContext.length,
  RegExp.lastMatch.length, RegExp.$1.length, RegExp.$2.length, RegExp.input.length].join());
/bcd/.test(t);
show("contexts", [RegExp.leftContext.length, RegExp["$'"].length, RegExp.lastMatch].join());
show("context units", RegExp.leftContext.slice(-3) + "," + RegExp.rightContext.slice(0, 3));

var g = /[bcd]/g;
g.lastIndex = a.length;
var seen = [];
while (g.test(t)) seen.push(g.lastIndex);
show("global", seen.join() + " then " + g.lastIndex);
g.lastIndex = t.length + 1;
show("past the end", g.exec(t) + " " + g.lastIndex);
var y = /bcd/y;
y.lastIndex = a.length;
show("sticky", y.test(t) + " " + y.lastIndex);
y.lastIndex = 5;
show("sticky miss", y.test(t) + " " + y.lastIndex);
var plain = /a/;
plain.lastIndex = 7;
show("not global", plain.test(t) + " " + plain.lastIndex);

match("look-behind", /(?<=abc)d/.exec(t));
show("negative look-behind", /(?<!c)d/.test(t));
match("look-ahead", /a(?=bcd)/.exec(t));
match("backreference", /(bcd)a{3}\1/.exec(a + "bcdaaabcd"));
match("ignore case", /ABCD/i.exec(t));
match("alternation", /cd(a)|zzz/.exec(t));
match("multiline", /^q$/m.exec(a + "\nq\n" + a));
show("boundary", /\bq\b/.test(a + " q " + a) + " " + /\bq\b/.test(t));
show("absent", [/z/.test(t), /\d/.test(t), /bcdz/.test(t)].join());

var face = "😀";
var faces = grow(face, 19);
var u = faces + "x" + faces;
show("pairs", [u.length, /^\u{1F600}+x\u{1F600}+$/u.test(u), /\uDE00/u.test(u), /\uDE00/.test(u),
  /\uD83D$/u.test(u), /[^\u{1F600}x]/u.test(u)].join());
match("pair class", /x(.)/u.exec(u));
var split = a + "\uD83D" + "\uDE00" + a;
match("joined pair", /(.)aaa/u.exec(split));
show("joined halves", /\u{1F600}/u.test(split) + " " + /\uD83D/u.test(split));
var odd = "p" + u + "\uD83D";
show("lone at end", /\uD83D$/u.test(odd) + " " + odd.length);

var exec = /a/;
var got;
exec.exec = function (input) { got = input; return null; };
show("own exec", exec.test(t) + " " + (got === t) + " " + got.length);
