function foo(a) {
    var r = a[0];
    if (r) r += a[1];
    if (r) r += a[2];
    if (r) r += a[3];
    if (r) r += a[4];
    return r;
}
var v = [1, 2, 3, 4, 5], total = 0;
for (var i = 0; i < 4000; ++i) total += foo(v);
print(total);
