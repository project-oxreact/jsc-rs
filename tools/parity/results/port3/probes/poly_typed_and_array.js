function sum4(a) { return a[0] + a[1] + a[2] + a[3]; }
var arr = [1, 2, 3, 4];
var u8 = new Uint8Array([1, 2, 3, 4]);
var i16 = new Int16Array([10, 20, 30, 40]);
var total = 0;
for (var i = 0; i < 1500; ++i) {
    var m = i % 3;
    total += sum4(m === 0 ? arr : (m === 1 ? u8 : i16));
}
print(total);
