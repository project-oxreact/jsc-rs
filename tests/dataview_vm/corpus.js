// Programs for the DataView differential tests. Every line is independent and prints what the
// pinned native shell prints; tests/dataview_vm.rs compares both shells with it and with its
// recorded output, corpus.golden.
function put(x, i, v) { x.setUint16(i, v, true) }
function get(x, i) { return x.getUint16(i, true) }
function make(n) { return new DataView(new ArrayBuffer(n)) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 0); print("Int8", d.getInt8(0), d.getInt8(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 0, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 1, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, -1, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 1.5, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, -1.5, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 2.5, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 127, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 128, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 255, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 256, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, -129, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 300.7, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 32767, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 32768, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 65535, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 65536.5, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 2147483647, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 2147483648, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, -2147483649, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 4294967295, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 4294967297, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 1e10, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 1e21, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, -1e21, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, NaN, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, Infinity, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, -Infinity, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, -0, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 0.1, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 16777217, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 65504, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 65520, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 1e-8, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 6e-8, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 3.4028235677973366e38, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 1.7976931348623157e308, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, 5e-324, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, "12", true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, " 7 ", true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, "0x10", true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, "abc", true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, true, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, false, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, null, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, undefined, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, [], true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, [5], true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, [1,2], true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, {}, true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt8(2, new Date(7), true); print(d.getInt8(2), d.getInt8(2, true), 1 / d.getInt8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(16 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(16 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8(16 - 1 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(16 - 1 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt8()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(); print(new Uint8Array(b) + "", d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, true); print(new Uint8Array(b) + "", d.getInt8(0, true), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, false); print(new Uint8Array(b) + "", d.getInt8(0, false), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, 1); print(new Uint8Array(b) + "", d.getInt8(0, 1), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, 0); print(new Uint8Array(b) + "", d.getInt8(0, 0), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, ''); print(new Uint8Array(b) + "", d.getInt8(0, ''), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, 'x'); print(new Uint8Array(b) + "", d.getInt8(0, 'x'), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, undefined); print(new Uint8Array(b) + "", d.getInt8(0, undefined), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, null); print(new Uint8Array(b) + "", d.getInt8(0, null), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, {}); print(new Uint8Array(b) + "", d.getInt8(0, {}), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, []); print(new Uint8Array(b) + "", d.getInt8(0, []), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, NaN); print(new Uint8Array(b) + "", d.getInt8(0, NaN), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, -0); print(new Uint8Array(b) + "", d.getInt8(0, -0), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt8(0, 258, 2); print(new Uint8Array(b) + "", d.getInt8(0, 2), d.getInt8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setInt8(0, 77); d.setInt8(8 - 1, 99); print(new Uint8Array(b) + "", d.getInt8(0), d.getInt8(8 - 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getInt8(8 - 1 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setInt8(8 - 1 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getInt8(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setInt8(0, 1), d.setInt8(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(1)); d.setInt8(0, 5); print(d.getInt8(0), d.getInt8(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setInt8(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getInt8(32 - 1)); r.resize(4); print(d.byteLength, o.byteLength, d.getInt8(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getInt8(0) } catch (e) { print(e) } try { f.setInt8(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getInt8(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getInt8(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setInt8(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 0); print("Uint8", d.getUint8(0), d.getUint8(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 0, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 1, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, -1, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 1.5, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, -1.5, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 2.5, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 127, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 128, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 255, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 256, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, -129, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 300.7, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 32767, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 32768, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 65535, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 65536.5, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 2147483647, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 2147483648, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, -2147483649, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 4294967295, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 4294967297, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 1e10, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 1e21, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, -1e21, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, NaN, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, Infinity, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, -Infinity, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, -0, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 0.1, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 16777217, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 65504, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 65520, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 1e-8, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 6e-8, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 3.4028235677973366e38, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 1.7976931348623157e308, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, 5e-324, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, "12", true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, " 7 ", true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, "0x10", true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, "abc", true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, true, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, false, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, null, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, undefined, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, [], true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, [5], true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, [1,2], true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, {}, true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint8(2, new Date(7), true); print(d.getUint8(2), d.getUint8(2, true), 1 / d.getUint8(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(16 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(16 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8(16 - 1 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(16 - 1 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint8()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(); print(new Uint8Array(b) + "", d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, true); print(new Uint8Array(b) + "", d.getUint8(0, true), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, false); print(new Uint8Array(b) + "", d.getUint8(0, false), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, 1); print(new Uint8Array(b) + "", d.getUint8(0, 1), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, 0); print(new Uint8Array(b) + "", d.getUint8(0, 0), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, ''); print(new Uint8Array(b) + "", d.getUint8(0, ''), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, 'x'); print(new Uint8Array(b) + "", d.getUint8(0, 'x'), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, undefined); print(new Uint8Array(b) + "", d.getUint8(0, undefined), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, null); print(new Uint8Array(b) + "", d.getUint8(0, null), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, {}); print(new Uint8Array(b) + "", d.getUint8(0, {}), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, []); print(new Uint8Array(b) + "", d.getUint8(0, []), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, NaN); print(new Uint8Array(b) + "", d.getUint8(0, NaN), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, -0); print(new Uint8Array(b) + "", d.getUint8(0, -0), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint8(0, 258, 2); print(new Uint8Array(b) + "", d.getUint8(0, 2), d.getUint8(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setUint8(0, 77); d.setUint8(8 - 1, 99); print(new Uint8Array(b) + "", d.getUint8(0), d.getUint8(8 - 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getUint8(8 - 1 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setUint8(8 - 1 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getUint8(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setUint8(0, 1), d.setUint8(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(1)); d.setUint8(0, 5); print(d.getUint8(0), d.getUint8(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setUint8(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getUint8(32 - 1)); r.resize(4); print(d.byteLength, o.byteLength, d.getUint8(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getUint8(0) } catch (e) { print(e) } try { f.setUint8(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getUint8(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getUint8(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setUint8(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 0); print("Int16", d.getInt16(0), d.getInt16(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 0, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 1, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, -1, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 1.5, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, -1.5, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 2.5, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 127, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 128, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 255, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 256, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, -129, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 300.7, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 32767, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 32768, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 65535, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 65536.5, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 2147483647, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 2147483648, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, -2147483649, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 4294967295, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 4294967297, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 1e10, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 1e21, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, -1e21, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, NaN, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, Infinity, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, -Infinity, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, -0, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 0.1, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 16777217, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 65504, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 65520, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 1e-8, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 6e-8, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 3.4028235677973366e38, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 1.7976931348623157e308, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, 5e-324, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, "12", true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, " 7 ", true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, "0x10", true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, "abc", true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, true, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, false, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, null, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, undefined, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, [], true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, [5], true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, [1,2], true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, {}, true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt16(2, new Date(7), true); print(d.getInt16(2), d.getInt16(2, true), 1 / d.getInt16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(16 - 2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(16 - 2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16(16 - 2 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(16 - 2 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt16()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(); print(new Uint8Array(b) + "", d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, true); print(new Uint8Array(b) + "", d.getInt16(0, true), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, false); print(new Uint8Array(b) + "", d.getInt16(0, false), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, 1); print(new Uint8Array(b) + "", d.getInt16(0, 1), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, 0); print(new Uint8Array(b) + "", d.getInt16(0, 0), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, ''); print(new Uint8Array(b) + "", d.getInt16(0, ''), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, 'x'); print(new Uint8Array(b) + "", d.getInt16(0, 'x'), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, undefined); print(new Uint8Array(b) + "", d.getInt16(0, undefined), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, null); print(new Uint8Array(b) + "", d.getInt16(0, null), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, {}); print(new Uint8Array(b) + "", d.getInt16(0, {}), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, []); print(new Uint8Array(b) + "", d.getInt16(0, []), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, NaN); print(new Uint8Array(b) + "", d.getInt16(0, NaN), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, -0); print(new Uint8Array(b) + "", d.getInt16(0, -0), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt16(0, 258, 2); print(new Uint8Array(b) + "", d.getInt16(0, 2), d.getInt16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setInt16(0, 77); d.setInt16(8 - 2, 99); print(new Uint8Array(b) + "", d.getInt16(0), d.getInt16(8 - 2)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getInt16(8 - 2 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setInt16(8 - 2 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getInt16(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setInt16(0, 1), d.setInt16(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(2)); d.setInt16(0, 5); print(d.getInt16(0), d.getInt16(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setInt16(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getInt16(32 - 2)); r.resize(4); print(d.byteLength, o.byteLength, d.getInt16(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getInt16(0) } catch (e) { print(e) } try { f.setInt16(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getInt16(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getInt16(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setInt16(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 0); print("Uint16", d.getUint16(0), d.getUint16(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 0, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 1, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, -1, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 1.5, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, -1.5, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 2.5, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 127, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 128, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 255, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 256, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, -129, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 300.7, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 32767, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 32768, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 65535, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 65536.5, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 2147483647, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 2147483648, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, -2147483649, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 4294967295, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 4294967297, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 1e10, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 1e21, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, -1e21, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, NaN, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, Infinity, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, -Infinity, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, -0, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 0.1, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 16777217, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 65504, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 65520, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 1e-8, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 6e-8, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 3.4028235677973366e38, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 1.7976931348623157e308, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, 5e-324, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, "12", true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, " 7 ", true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, "0x10", true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, "abc", true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, true, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, false, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, null, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, undefined, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, [], true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, [5], true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, [1,2], true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, {}, true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint16(2, new Date(7), true); print(d.getUint16(2), d.getUint16(2, true), 1 / d.getUint16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(16 - 2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(16 - 2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16(16 - 2 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(16 - 2 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint16()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(); print(new Uint8Array(b) + "", d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, true); print(new Uint8Array(b) + "", d.getUint16(0, true), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, false); print(new Uint8Array(b) + "", d.getUint16(0, false), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, 1); print(new Uint8Array(b) + "", d.getUint16(0, 1), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, 0); print(new Uint8Array(b) + "", d.getUint16(0, 0), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, ''); print(new Uint8Array(b) + "", d.getUint16(0, ''), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, 'x'); print(new Uint8Array(b) + "", d.getUint16(0, 'x'), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, undefined); print(new Uint8Array(b) + "", d.getUint16(0, undefined), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, null); print(new Uint8Array(b) + "", d.getUint16(0, null), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, {}); print(new Uint8Array(b) + "", d.getUint16(0, {}), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, []); print(new Uint8Array(b) + "", d.getUint16(0, []), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, NaN); print(new Uint8Array(b) + "", d.getUint16(0, NaN), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, -0); print(new Uint8Array(b) + "", d.getUint16(0, -0), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint16(0, 258, 2); print(new Uint8Array(b) + "", d.getUint16(0, 2), d.getUint16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setUint16(0, 77); d.setUint16(8 - 2, 99); print(new Uint8Array(b) + "", d.getUint16(0), d.getUint16(8 - 2)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getUint16(8 - 2 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setUint16(8 - 2 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getUint16(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setUint16(0, 1), d.setUint16(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(2)); d.setUint16(0, 5); print(d.getUint16(0), d.getUint16(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setUint16(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getUint16(32 - 2)); r.resize(4); print(d.byteLength, o.byteLength, d.getUint16(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getUint16(0) } catch (e) { print(e) } try { f.setUint16(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getUint16(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getUint16(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setUint16(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 0); print("Int32", d.getInt32(0), d.getInt32(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 0, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 1, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, -1, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 1.5, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, -1.5, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 2.5, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 127, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 128, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 255, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 256, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, -129, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 300.7, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 32767, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 32768, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 65535, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 65536.5, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 2147483647, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 2147483648, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, -2147483649, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 4294967295, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 4294967297, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 1e10, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 1e21, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, -1e21, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, NaN, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, Infinity, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, -Infinity, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, -0, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 0.1, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 16777217, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 65504, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 65520, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 1e-8, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 6e-8, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 3.4028235677973366e38, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 1.7976931348623157e308, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, 5e-324, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, "12", true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, " 7 ", true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, "0x10", true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, "abc", true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, true, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, false, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, null, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, undefined, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, [], true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, [5], true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, [1,2], true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, {}, true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setInt32(2, new Date(7), true); print(d.getInt32(2), d.getInt32(2, true), 1 / d.getInt32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(16 - 4)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(16 - 4, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32(16 - 4 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(16 - 4 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getInt32()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(); print(new Uint8Array(b) + "", d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, true); print(new Uint8Array(b) + "", d.getInt32(0, true), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, false); print(new Uint8Array(b) + "", d.getInt32(0, false), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, 1); print(new Uint8Array(b) + "", d.getInt32(0, 1), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, 0); print(new Uint8Array(b) + "", d.getInt32(0, 0), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, ''); print(new Uint8Array(b) + "", d.getInt32(0, ''), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, 'x'); print(new Uint8Array(b) + "", d.getInt32(0, 'x'), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, undefined); print(new Uint8Array(b) + "", d.getInt32(0, undefined), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, null); print(new Uint8Array(b) + "", d.getInt32(0, null), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, {}); print(new Uint8Array(b) + "", d.getInt32(0, {}), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, []); print(new Uint8Array(b) + "", d.getInt32(0, []), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, NaN); print(new Uint8Array(b) + "", d.getInt32(0, NaN), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, -0); print(new Uint8Array(b) + "", d.getInt32(0, -0), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setInt32(0, 258, 2); print(new Uint8Array(b) + "", d.getInt32(0, 2), d.getInt32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setInt32(0, 77); d.setInt32(8 - 4, 99); print(new Uint8Array(b) + "", d.getInt32(0), d.getInt32(8 - 4)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getInt32(8 - 4 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setInt32(8 - 4 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getInt32(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setInt32(0, 1), d.setInt32(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setInt32(0, 5); print(d.getInt32(0), d.getInt32(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setInt32(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getInt32(32 - 4)); r.resize(4); print(d.byteLength, o.byteLength, d.getInt32(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getInt32(0) } catch (e) { print(e) } try { f.setInt32(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getInt32(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getInt32(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setInt32(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 0); print("Uint32", d.getUint32(0), d.getUint32(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 0, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 1, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, -1, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 1.5, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, -1.5, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 2.5, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 127, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 128, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 255, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 256, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, -129, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 300.7, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 32767, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 32768, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 65535, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 65536.5, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 2147483647, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 2147483648, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, -2147483649, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 4294967295, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 4294967297, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 1e10, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 1e21, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, -1e21, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, NaN, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, Infinity, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, -Infinity, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, -0, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 0.1, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 16777217, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 65504, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 65520, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 1e-8, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 6e-8, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 3.4028235677973366e38, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 1.7976931348623157e308, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, 5e-324, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, "12", true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, " 7 ", true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, "0x10", true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, "abc", true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, true, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, false, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, null, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, undefined, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, [], true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, [5], true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, [1,2], true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, {}, true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setUint32(2, new Date(7), true); print(d.getUint32(2), d.getUint32(2, true), 1 / d.getUint32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(16 - 4)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(16 - 4, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32(16 - 4 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(16 - 4 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getUint32()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(); print(new Uint8Array(b) + "", d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, true); print(new Uint8Array(b) + "", d.getUint32(0, true), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, false); print(new Uint8Array(b) + "", d.getUint32(0, false), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, 1); print(new Uint8Array(b) + "", d.getUint32(0, 1), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, 0); print(new Uint8Array(b) + "", d.getUint32(0, 0), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, ''); print(new Uint8Array(b) + "", d.getUint32(0, ''), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, 'x'); print(new Uint8Array(b) + "", d.getUint32(0, 'x'), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, undefined); print(new Uint8Array(b) + "", d.getUint32(0, undefined), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, null); print(new Uint8Array(b) + "", d.getUint32(0, null), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, {}); print(new Uint8Array(b) + "", d.getUint32(0, {}), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, []); print(new Uint8Array(b) + "", d.getUint32(0, []), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, NaN); print(new Uint8Array(b) + "", d.getUint32(0, NaN), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, -0); print(new Uint8Array(b) + "", d.getUint32(0, -0), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setUint32(0, 258, 2); print(new Uint8Array(b) + "", d.getUint32(0, 2), d.getUint32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setUint32(0, 77); d.setUint32(8 - 4, 99); print(new Uint8Array(b) + "", d.getUint32(0), d.getUint32(8 - 4)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getUint32(8 - 4 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setUint32(8 - 4 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getUint32(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setUint32(0, 1), d.setUint32(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setUint32(0, 5); print(d.getUint32(0), d.getUint32(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setUint32(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getUint32(32 - 4)); r.resize(4); print(d.byteLength, o.byteLength, d.getUint32(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getUint32(0) } catch (e) { print(e) } try { f.setUint32(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getUint32(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getUint32(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setUint32(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 0); print("Float16", d.getFloat16(0), d.getFloat16(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 0, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 1, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, -1, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 1.5, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, -1.5, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 2.5, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 127, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 128, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 255, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 256, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, -129, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 300.7, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 32767, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 32768, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 65535, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 65536.5, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 2147483647, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 2147483648, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, -2147483649, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 4294967295, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 4294967297, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 1e10, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 1e21, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, -1e21, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, NaN, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, Infinity, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, -Infinity, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, -0, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 0.1, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 16777217, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 65504, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 65520, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 1e-8, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 6e-8, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 3.4028235677973366e38, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 1.7976931348623157e308, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, 5e-324, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, "12", true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, " 7 ", true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, "0x10", true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, "abc", true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, true, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, false, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, null, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, undefined, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, [], true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, [5], true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, [1,2], true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, {}, true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat16(2, new Date(7), true); print(d.getFloat16(2), d.getFloat16(2, true), 1 / d.getFloat16(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(16 - 2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(16 - 2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16(16 - 2 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(16 - 2 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat16()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(); print(new Uint8Array(b) + "", d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, true); print(new Uint8Array(b) + "", d.getFloat16(0, true), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, false); print(new Uint8Array(b) + "", d.getFloat16(0, false), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, 1); print(new Uint8Array(b) + "", d.getFloat16(0, 1), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, 0); print(new Uint8Array(b) + "", d.getFloat16(0, 0), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, ''); print(new Uint8Array(b) + "", d.getFloat16(0, ''), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, 'x'); print(new Uint8Array(b) + "", d.getFloat16(0, 'x'), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, undefined); print(new Uint8Array(b) + "", d.getFloat16(0, undefined), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, null); print(new Uint8Array(b) + "", d.getFloat16(0, null), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, {}); print(new Uint8Array(b) + "", d.getFloat16(0, {}), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, []); print(new Uint8Array(b) + "", d.getFloat16(0, []), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, NaN); print(new Uint8Array(b) + "", d.getFloat16(0, NaN), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, -0); print(new Uint8Array(b) + "", d.getFloat16(0, -0), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat16(0, 258, 2); print(new Uint8Array(b) + "", d.getFloat16(0, 2), d.getFloat16(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setFloat16(0, 77); d.setFloat16(8 - 2, 99); print(new Uint8Array(b) + "", d.getFloat16(0), d.getFloat16(8 - 2)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getFloat16(8 - 2 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setFloat16(8 - 2 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getFloat16(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setFloat16(0, 1), d.setFloat16(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(2)); d.setFloat16(0, 5); print(d.getFloat16(0), d.getFloat16(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setFloat16(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getFloat16(32 - 2)); r.resize(4); print(d.byteLength, o.byteLength, d.getFloat16(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getFloat16(0) } catch (e) { print(e) } try { f.setFloat16(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getFloat16(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getFloat16(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setFloat16(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 0); print("Float32", d.getFloat32(0), d.getFloat32(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 0, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 1, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, -1, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 1.5, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, -1.5, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 2.5, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 127, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 128, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 255, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 256, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, -129, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 300.7, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 32767, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 32768, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 65535, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 65536.5, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 2147483647, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 2147483648, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, -2147483649, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 4294967295, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 4294967297, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 1e10, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 1e21, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, -1e21, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, NaN, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, Infinity, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, -Infinity, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, -0, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 0.1, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 16777217, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 65504, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 65520, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 1e-8, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 6e-8, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 3.4028235677973366e38, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 1.7976931348623157e308, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, 5e-324, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, "12", true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, " 7 ", true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, "0x10", true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, "abc", true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, true, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, false, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, null, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, undefined, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, [], true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, [5], true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, [1,2], true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, {}, true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat32(2, new Date(7), true); print(d.getFloat32(2), d.getFloat32(2, true), 1 / d.getFloat32(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(16 - 4)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(16 - 4, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32(16 - 4 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(16 - 4 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat32()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(); print(new Uint8Array(b) + "", d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, true); print(new Uint8Array(b) + "", d.getFloat32(0, true), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, false); print(new Uint8Array(b) + "", d.getFloat32(0, false), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, 1); print(new Uint8Array(b) + "", d.getFloat32(0, 1), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, 0); print(new Uint8Array(b) + "", d.getFloat32(0, 0), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, ''); print(new Uint8Array(b) + "", d.getFloat32(0, ''), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, 'x'); print(new Uint8Array(b) + "", d.getFloat32(0, 'x'), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, undefined); print(new Uint8Array(b) + "", d.getFloat32(0, undefined), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, null); print(new Uint8Array(b) + "", d.getFloat32(0, null), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, {}); print(new Uint8Array(b) + "", d.getFloat32(0, {}), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, []); print(new Uint8Array(b) + "", d.getFloat32(0, []), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, NaN); print(new Uint8Array(b) + "", d.getFloat32(0, NaN), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, -0); print(new Uint8Array(b) + "", d.getFloat32(0, -0), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat32(0, 258, 2); print(new Uint8Array(b) + "", d.getFloat32(0, 2), d.getFloat32(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setFloat32(0, 77); d.setFloat32(8 - 4, 99); print(new Uint8Array(b) + "", d.getFloat32(0), d.getFloat32(8 - 4)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getFloat32(8 - 4 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setFloat32(8 - 4 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getFloat32(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setFloat32(0, 1), d.setFloat32(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setFloat32(0, 5); print(d.getFloat32(0), d.getFloat32(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setFloat32(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getFloat32(32 - 4)); r.resize(4); print(d.byteLength, o.byteLength, d.getFloat32(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getFloat32(0) } catch (e) { print(e) } try { f.setFloat32(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getFloat32(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getFloat32(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setFloat32(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 0); print("Float64", d.getFloat64(0), d.getFloat64(0, true), d.byteLength, d.byteOffset, d.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 0, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 1, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, -1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, -1, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 1.5, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, -1.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, -1.5, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 2.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 2.5, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 127); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 127, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 128); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 128, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 255); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 255, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 256); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 256, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, -129); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, -129, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 300.7); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 300.7, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 32767); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 32767, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 32768); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 32768, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 65535); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 65535, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 65536.5); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 65536.5, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 2147483647); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 2147483647, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 2147483648); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 2147483648, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, -2147483649); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, -2147483649, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 4294967295); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 4294967295, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 4294967297); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 4294967297, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 1e10); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 1e10, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 1e21, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, -1e21); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, -1e21, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, NaN); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, NaN, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, Infinity, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, -Infinity); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, -Infinity, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, -0); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, -0, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 0.1); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 0.1, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 16777217); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 16777217, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 65504); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 65504, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 65520); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 65520, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 1e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 1e-8, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 6e-8); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 6e-8, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 3.4028235677973366e38); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 3.4028235677973366e38, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 1.7976931348623157e308); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 1.7976931348623157e308, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 5e-324); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, 5e-324, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, "12"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, "12", true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, " 7 "); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, " 7 ", true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, "0x10"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, "0x10", true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, "abc"); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, "abc", true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, true); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, true, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, false); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, false, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, null); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, null, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, undefined); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, undefined, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, []); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, [], true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, [5]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, [5], true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, [1,2]); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, [1,2], true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, {}); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, {}, true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, new Date(7)); var c = new ArrayBuffer(16); var l = new DataView(c); l.setFloat64(2, new Date(7), true); print(d.getFloat64(2), d.getFloat64(2, true), 1 / d.getFloat64(2), new Uint8Array(b) + "", new Uint8Array(c) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(2)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(-1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(-1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(-0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(-0, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(-0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(-0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(0.5)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0.5, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(1.9)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(1.9, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64('2')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64('2', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(NaN)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(NaN, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(undefined)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(undefined, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(null)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(null, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(true, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64('x')) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64('x', 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(-Infinity)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(-Infinity, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(2 ** 53)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2 ** 53, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(2 ** 53 - 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2 ** 53 - 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(2 ** 32)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(2 ** 32, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(15)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(15, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(16)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(16, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(17)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(17, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(16 - 8)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(16 - 8, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64(16 - 8 + 1)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(16 - 8 + 1, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64([1])) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64([1], 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64({})) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64({}, 1); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.getFloat64()) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(); print(new Uint8Array(b) + "", d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0); print(new Uint8Array(b) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, true); print(new Uint8Array(b) + "", d.getFloat64(0, true), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, false); print(new Uint8Array(b) + "", d.getFloat64(0, false), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, 1); print(new Uint8Array(b) + "", d.getFloat64(0, 1), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, 0); print(new Uint8Array(b) + "", d.getFloat64(0, 0), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, ''); print(new Uint8Array(b) + "", d.getFloat64(0, ''), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, 'x'); print(new Uint8Array(b) + "", d.getFloat64(0, 'x'), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, undefined); print(new Uint8Array(b) + "", d.getFloat64(0, undefined), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, null); print(new Uint8Array(b) + "", d.getFloat64(0, null), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, {}); print(new Uint8Array(b) + "", d.getFloat64(0, {}), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, []); print(new Uint8Array(b) + "", d.getFloat64(0, []), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, NaN); print(new Uint8Array(b) + "", d.getFloat64(0, NaN), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, -0); print(new Uint8Array(b) + "", d.getFloat64(0, -0), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 258, 2); print(new Uint8Array(b) + "", d.getFloat64(0, 2), d.getFloat64(0)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b, 4, 8); d.setFloat64(0, 77); d.setFloat64(8 - 8, 99); print(new Uint8Array(b) + "", d.getFloat64(0), d.getFloat64(8 - 8)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.getFloat64(8 - 8 + 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16), 4, 8); print(d.setFloat64(8 - 8 + 1, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(0)); print(d.getFloat64(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(16)); print(d.setFloat64(0, 1), d.setFloat64(0, 2, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(8)); d.setFloat64(0, 5); print(d.getFloat64(0), d.getFloat64(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 32}); var d = new DataView(r); var f = new DataView(r, 0, 8); var o = new DataView(r, 4); d.setFloat64(0, 9); print(d.byteLength, f.byteLength, o.byteLength); r.resize(32); print(d.byteLength, f.byteLength, o.byteLength, d.getFloat64(32 - 8)); r.resize(4); print(d.byteLength, o.byteLength, d.getFloat64(0)); try { f.byteLength } catch (e) { print(e) } try { f.byteOffset } catch (e) { print(e) } try { f.getFloat64(0) } catch (e) { print(e) } try { f.setFloat64(0, 1) } catch (e) { print(e) } r.resize(8); print(f.byteLength, f.byteOffset, o.byteLength, f.getFloat64(0)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var o = new DataView(r, 6); r.resize(5); try { print(o.byteLength) } catch (e) { print(e) } try { print(o.byteOffset) } catch (e) { print(e) } try { print(o.getFloat64(0)) } catch (e) { print(e) } r.resize(6); print(o.byteLength, o.byteOffset); r.resize(7); print(o.byteLength, o.byteOffset); o.setFloat64(0, 1); print(new Uint8Array(r) + "") } catch (e) { print(e) }
try { print(new DataView()) } catch (e) { print(e) }
try { print(new DataView(undefined)) } catch (e) { print(e) }
try { print(new DataView(null)) } catch (e) { print(e) }
try { print(new DataView(1)) } catch (e) { print(e) }
try { print(new DataView({})) } catch (e) { print(e) }
try { print(new DataView([])) } catch (e) { print(e) }
try { print(new DataView('abc')) } catch (e) { print(e) }
try { print(new DataView(new Uint8Array(4))) } catch (e) { print(e) }
try { print(new DataView(new Uint8Array(4).buffer).byteLength) } catch (e) { print(e) }
try { print(new DataView(new DataView(new ArrayBuffer(4)))) } catch (e) { print(e) }
try { print(DataView(new ArrayBuffer(4))) } catch (e) { print(e) }
try { print(DataView()) } catch (e) { print(e) }
try { print(DataView(1)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8)).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8)).byteOffset) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(0)).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 8).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 9)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2 ** 53)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2 ** 53 - 1)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), -1)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), -0.5).byteOffset) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 1.9).byteOffset) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), '3').byteOffset) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), NaN).byteOffset) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), undefined).byteOffset) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), null).byteOffset) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), Infinity)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 'x').byteOffset) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 0, 8).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 0, 9)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 4, 4).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 4, 5)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 8, 0).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 8, 1)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2, -1)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2, undefined).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2, null).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2, NaN).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2, '3').byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2, Infinity)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 2, 2 ** 53)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 9, -1)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), -1, -1)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 9, 100)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 9, Infinity)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 1, 2, 3).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), 0.5, 2.5).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8), undefined, 3).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8, {maxByteLength: 16})).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8, {maxByteLength: 16}), 4).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8, {maxByteLength: 16}), 4, 2).byteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8, {maxByteLength: 16}), 0, 9)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8, {maxByteLength: 16}), 9)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(8, {maxByteLength: 16}), 8).byteLength) } catch (e) { print(e) }
try { print(typeof new DataView(new ArrayBuffer(1))) } catch (e) { print(e) }
try { print(typeof DataView) } catch (e) { print(e) }
try { print(ArrayBuffer.isView(new DataView(new ArrayBuffer(1)))) } catch (e) { print(e) }
try { print(Array.isArray(new DataView(new ArrayBuffer(1)))) } catch (e) { print(e) }
try { print(String(new DataView(new ArrayBuffer(1)))) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(1)) + '') } catch (e) { print(e) }
try { print(`${new DataView(new ArrayBuffer(1))}`) } catch (e) { print(e) }
try { print([new DataView(new ArrayBuffer(1))].join()) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(1)).toString()) } catch (e) { print(e) }
try { print(+new DataView(new ArrayBuffer(1))) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(1)) * 2) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(1)) == '[object DataView]') } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(1)) ? 1 : 2) } catch (e) { print(e) }
try { print(!new DataView(new ArrayBuffer(1))) } catch (e) { print(e) }
try { print(new Uint8Array(new DataView(new ArrayBuffer(4))).length) } catch (e) { print(e) }
try { print(new ArrayBuffer(new DataView(new ArrayBuffer(4))).byteLength) } catch (e) { print(e) }
try { print(new Float64Array([new DataView(new ArrayBuffer(4))]) + '') } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).valueOf() + '') } catch (e) { print(e) }
try { print(1) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).foo) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4))[0]) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4))[-1]) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).length) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).BYTES_PER_ELEMENT) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).maxByteLength) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).resizable) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.x = 5; d[0] = 7; d[9] = 1; d['-0'] = 2; print(d.x, d[0], d[9], d['-0'], 'x' in d, 0 in d, 1 in d, d.byteLength) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); print('byteLength' in d, 'byteOffset' in d, 'buffer' in d, 'getInt8' in d, 'setFloat64' in d, 'getBigInt64' in d, 'constructor' in d, 'toString' in d, 'length' in d, 'foo' in d, 0 in d, 'resize' in d) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.x = 1; print(delete d.x, 'x' in d, delete d.byteLength, delete d.nothing, delete d[0], d.byteLength) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.byteLength = 9; d.byteOffset = 9; d.buffer = 9; print(d.byteLength, d.byteOffset, d.buffer.byteLength) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.length = 9; d.getInt8 = 3; print(d.length) } catch (e) { print(e) }
try { (function () { 'use strict'; var d = new DataView(new ArrayBuffer(4)); d.byteLength = 9 })() } catch (e) { print(e) }
try { (function () { 'use strict'; var d = new DataView(new ArrayBuffer(4)); d.byteOffset = 9 })() } catch (e) { print(e) }
try { (function () { 'use strict'; var d = new DataView(new ArrayBuffer(4)); d.buffer = 9 })() } catch (e) { print(e) }
try { (function () { 'use strict'; var d = new DataView(new ArrayBuffer(4)); d.x = 9; d[3] = 4; print(d.x, d[3]) })() } catch (e) { print(e) }
try { (function () { 'use strict'; var d = new DataView(new ArrayBuffer(4)); print(delete d.x, delete d[1]) })() } catch (e) { print(e) }
try { (function () { 'use strict'; var d = new DataView(new ArrayBuffer(4)); print(delete d.byteLength) })() } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var d = new DataView(r); r.resize(0); print(d.byteLength, d.byteOffset, d.buffer === r); d.byteLength = 5; print(d.byteLength) } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var d = new DataView(r, 4, 4); r.resize(6); print(d.buffer === r, 'byteLength' in d); d.byteLength } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var d = new DataView(r, 4, 4); r.resize(6); (function () { 'use strict'; d.byteLength = 1 })() } catch (e) { print(e) }
try { var r = new ArrayBuffer(8, {maxByteLength: 16}); var d = new DataView(r, 4, 4); r.resize(6); d.x = 1; print(d.x) } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var d = new DataView(b); print(d.buffer === b, d.buffer === d.buffer, d.buffer.byteLength, new DataView(d.buffer).buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var d = new DataView(b, 2, 4); var u = new Uint8Array(b); var w = new Uint16Array(b); d.setUint8(0, 200); u[3] = 7; w[3] = 0x0102; print(d.getUint8(0), d.getUint8(1), d.getUint16(2), d.getUint16(2, true), u + '', w + '') } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var a = new DataView(b), c = new DataView(b, 4); a.setInt32(4, 0x01020304); print(c.getInt32(0), c.getInt32(0, true), c.getUint8(0), c.getUint8(3)); c.setUint8(1, 255); print(a.getUint32(4).toString(), a.getInt32(4)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var d = new DataView(b); d.setFloat64(0, 1.5); var u = new Float64Array(b); print(new Uint8Array(b) + '', u[0] === d.getFloat64(0, true), u[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var f = new Float32Array(b); f[0] = 1.5; f[1] = -2; var d = new DataView(b); print(d.getFloat32(0, true), d.getFloat32(4, true), d.getFloat32(0), d.getUint32(0, true)) } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var d = new DataView(b); d.setFloat32(0, NaN); d.setFloat64(0, NaN, true); print(new Uint8Array(b) + '', d.getFloat64(0), 1 / d.getFloat64(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(8)); d.setFloat64(0, -0); print(1 / d.getFloat64(0), 1 / d.getFloat32(0), 1 / d.getFloat16(0), d.getInt8(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(8)); d.setUint32(0, 0xdeadbeef); print(d.getUint32(0), d.getInt32(0), d.getUint16(0), d.getInt16(2), d.getUint8(1), d.getInt8(1), d.getUint32(0, true), d.getInt32(0, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(8)); d.setInt16(0, -2); print(d.getUint16(0), d.getInt16(0), d.getUint16(0, true), d.getUint8(0), d.getUint8(1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(8)); d.setUint8(7, 255); d.setUint8(0, 1); print(d.getFloat64(0), d.getFloat64(0, true), d.getFloat32(4), d.getFloat16(6), d.getFloat16(6, true)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); for (var i = 0; i < 4; ++i) d.setUint8(i, i * 40); var s = ''; for (var i = 0; i < 4; ++i) s += d.getUint8(i) + ','; print(s) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.getInt8(0, {}); print(d.getInt16(0, {}), d.getInt16(0, '')) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); print(d.setInt8(5, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setInt8(-1, {valueOf: 1}) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setInt8(2 ** 53, {valueOf: 1}) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setFloat64(1, 'x', {}); print(d.getFloat64(1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); print(d.setInt8(-1, 1)) } catch (e) { print(e) }
try { print(1) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setInt8(0, 'abc'); d.setInt8(1, '0x41'); d.setInt8(2, ' 5 '); d.setInt8(3, [7]); print(d.getInt8(0), d.getInt8(1), d.getInt8(2), d.getInt8(3)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setInt8(0, new Date(300)); print(d.getInt8(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); d.setUint8(0, new Uint8Array([9])); d.setUint8(1, new Uint8Array([9, 9])); print(d.getUint8(0), d.getUint8(1)) } catch (e) { print(e) }
try { print(2) } catch (e) { print(e) }
try { var d = {}; d.getInt8(0) } catch (e) { print(e) }
try { var d = [1]; d.setInt8(0, 1) } catch (e) { print(e) }
try { var d = new Uint8Array(4); d.getInt8(0) } catch (e) { print(e) }
try { var d = new ArrayBuffer(4); d.getInt8(0) } catch (e) { print(e) }
try { var d = 5; d.getInt8(0) } catch (e) { print(e) }
try { var d = 'abc'; d.setInt8(0, 1) } catch (e) { print(e) }
try { var d; d.getInt8(0) } catch (e) { print(e) }
try { var d = null; d.setInt8(0, 1) } catch (e) { print(e) }
try { var d = new Date(0); d.getUint8(0) } catch (e) { print(e) }
try { var d = null; var n = 0; d.getInt8(n++); print(n) } catch (e) { print(e) }
try { var d = {}; var n = 0; try { d.getInt8(n++) } catch (e) { print(n) } } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); print(d.getInt8(0) === 0, d.setInt8(0, 1) === undefined, typeof d.getInt8(0), typeof d.setInt8(0, 1)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); var n = 0; d.setInt8(n++, n++); print(n, d.getInt8(0)) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(8)); var c = 0; for (var i = 0; i < 8; ++i) { d.setUint8(i, i); c += d.getUint8(i); } print(c) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(8)); put(d, 2, 0xabcd); print(get(d, 2), d.getUint16(2), d.getUint8(2)) } catch (e) { print(e) }
try { var d = make(4); d.setInt32(0, -5); print(d.getInt32(0), make(2).byteLength, make(0).byteLength) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(4)); print(d.valueOf() === d, d.toString(), d.valueOf() + '') } catch (e) { print(e) }
try { var keep = new DataView(new ArrayBuffer(16)); keep.setUint32(4, 0xCAFEBABE); var kb = keep.buffer; for (var i = 0; i < 300; ++i) { var t = new DataView(new ArrayBuffer(1 << 12), i); t.setInt8(0, i); var o = {n: i}; if (o.byteLength !== undefined || o.byteOffset !== undefined) print('stale') } print(keep.getUint32(4).toString(16), keep.buffer === kb, kb.byteLength, new DataView(kb).getUint8(4)) } catch (e) { print(e) }
try { var held = {}; held.v = new DataView(new ArrayBuffer(8), 2); held.v.setUint8(1, 77); var list = [new DataView(new ArrayBuffer(2)), new DataView(new ArrayBuffer(4), 1, 2)]; list[1].setInt16(0, -3); for (var i = 0; i < 300; ++i) { new DataView(new ArrayBuffer(1 << 13)); {} } print(held.v.getUint8(1), held.v.byteLength, held.v.byteOffset, list[1].getInt16(0), list[0].byteLength, list[1].byteOffset) } catch (e) { print(e) }
try { var d; for (var i = 0; i < 40; ++i) { var u = new Uint8Array(1 << 18); d = new DataView(u.buffer, i, 8); d.setUint8(0, i) } print(d.getUint8(0), d.byteOffset, d.byteLength, d.buffer.byteLength) } catch (e) { print(e) }
try { var ds = []; for (var i = 0; i < 40; ++i) { var d = new DataView(new ArrayBuffer(64)); d.setInt8(i, i); ds.push(d) } var s = 0; for (var i = 0; i < 40; ++i) s += ds[i].getInt8(i); print(s, ds.length) } catch (e) { print(e) }
try { var total = 0; for (var i = 0; i < 400; ++i) { var d = new DataView(new ArrayBuffer(1 << 16)); d.setFloat64(8, i); total += d.getFloat64(8) } print(total) } catch (e) { print(e) }
try { var d = new DataView(new ArrayBuffer(8)); for (var i = 0; i < 500; ++i) { d.setFloat64(0, i / 3); if (d.getFloat64(0) !== i / 3) print('diff', i); d.setInt32(0, -i, true); if (d.getInt32(0, true) !== -i) print('diff2', i) } print('ok') } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 1 << 20}); var d = new DataView(r); for (var i = 0; i < 300; ++i) { r.resize((i % 5) * 16 + 16); d.setInt8(0, i) } print(d.byteLength, d.getInt8(0), r.byteLength) } catch (e) { print(e) }
try { print(3) } catch (e) { print(e) }
