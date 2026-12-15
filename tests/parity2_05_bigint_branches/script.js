// Every relational operator, as a value and as a branch condition, with a
// BigInt on either side. Constants and globals reach the fused branches.
var pairs = [['2', 2n], [2, 2n], [2n, 2], [2n, '2'], [1, 2n], [2n, 1], [3, 2n], [1n, 'x'], ['x', 1n],
             [1n, NaN], [NaN, 1n], [undefined, 1n], [1n, undefined], [null, 0n], [true, 1n], [2n, 2n], [1n, 2n]];
var a, b;
for (var i = 0; i < pairs.length; i++) {
  a = pairs[i][0]; b = pairs[i][1];
  var value = [a < b, a <= b, a > b, a >= b].map(Number).join('');
  var branch = [a < b ? 1 : 0, a <= b ? 1 : 0, a > b ? 1 : 0, a >= b ? 1 : 0].join('');
  var not = [!(a < b) ? 1 : 0, !(a <= b) ? 1 : 0, !(a > b) ? 1 : 0, !(a >= b) ? 1 : 0].join('');
  var loop = '';
  while (a < b) { loop += 'l'; break } while (a <= b) { loop += 'e'; break }
  while (a > b) { loop += 'g'; break } while (a >= b) { loop += 'h'; break }
  for (; a < b;) { loop += 'f'; break }
  print([typeof a, String(a), typeof b, String(b), value, branch, not, loop].join('|'));
}
// A counted loop with a BigInt bound stops at the bound.
var n = 0; for (var k = 0; k < 10n; k++) n++; print(n);
n = 0; for (var m = 0n; m <= 10; m++) n++; print(n);
n = 0; for (var d = 10n; d > 0; d--) n++; print(n);
function f(x, y) { return [x < y ? 1 : 0, x <= y ? 1 : 0, x > y ? 1 : 0, x >= y ? 1 : 0].join('') }
for (var p of pairs) print(f(p[0], p[1]));
// Literal operands in a function also reach the fused branches.
print((function (q) {
  return [1n < 'x' ? 1 : 0, q < 'x' ? 1 : 0, 2 < 2n ? 1 : 0, 2 > 2n ? 1 : 0, 1n < NaN ? 1 : 0, 2 <= 2n ? 1 : 0].join('');
})(1n));
