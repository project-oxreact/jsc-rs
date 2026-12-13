// Programs for the BigInt64Array and BigUint64Array differential tests. Every line is independent and
// prints what the pinned native shell prints; tests/typed_bigint.rs compares both shells with it and
// with its recorded output, corpus.golden.
try { var a = new BigInt64Array(2); a[1] = 0n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([0n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = -1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([-1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 255n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([255n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 256n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([256n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 65535n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([65535n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 4294967295n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([4294967295n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 4294967296n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([4294967296n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 31n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 31n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 32n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 32n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 53n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 53n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 62n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 62n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 63n - 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 63n - 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 63n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 63n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 63n + 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 63n + 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = -(2n ** 63n); print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([-(2n ** 63n)]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = -(2n ** 63n) - 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([-(2n ** 63n) - 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 64n - 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 64n - 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 64n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 64n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 64n + 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 64n + 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = -(2n ** 64n); print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([-(2n ** 64n)]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = -(2n ** 64n) + 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([-(2n ** 64n) + 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 65n + 7n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 65n + 7n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 128n - 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 128n - 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = -(2n ** 200n) - 3n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([-(2n ** 200n) - 3n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 2n ** 200n + 3n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 200n + 3n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 0x7fffffffffffffffn; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([0x7fffffffffffffffn]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 0xffffffffffffffffn; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([0xffffffffffffffffn]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = true; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([true]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = false; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([false]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '12'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['12']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = ' 7 '; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([' 7 ']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '0x10'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['0x10']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '0b101'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['0b101']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '0o17'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['0o17']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '-5'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['-5']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '+5'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['+5']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = ''; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '  '; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['  ']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '18446744073709551615'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['18446744073709551615']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '18446744073709551616'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['18446744073709551616']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '-9223372036854775809'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['-9223372036854775809']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '9223372036854775808'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['9223372036854775808']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '1e3'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['1e3']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '1.5'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['1.5']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 'abc'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['abc']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '0x'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['0x']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '-0x10'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['-0x10']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '12n'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['12n']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '1_0'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['1_0']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '\n42\t'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['\n42\t']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = '00012'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(['00012']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 1; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 0; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([0]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = -0; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([-0]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = 1.5; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1.5]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = NaN; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([NaN]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = Infinity; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([Infinity]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = undefined; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([undefined]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = null; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([null]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = Symbol(); print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([Symbol()]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[1] = Symbol('x'); print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([Symbol('x')]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[1] = 0n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[7] = 0n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); a['2'] = 0n; a[-1] = 0n; a[1.5] = 0n; a['x'] = 0n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[1] = 5n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[7] = 5n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); a['2'] = 5n; a[-1] = 5n; a[1.5] = 5n; a['x'] = 5n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[1] = -5n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[7] = -5n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); a['2'] = -5n; a[-1] = -5n; a[1.5] = -5n; a['x'] = -5n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[1] = 2n ** 63n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[7] = 2n ** 63n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); a['2'] = 2n ** 63n; a[-1] = 2n ** 63n; a[1.5] = 2n ** 63n; a['x'] = 2n ** 63n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[1] = 2n ** 64n - 1n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[7] = 2n ** 64n - 1n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); a['2'] = 2n ** 64n - 1n; a[-1] = 2n ** 64n - 1n; a[1.5] = 2n ** 64n - 1n; a['x'] = 2n ** 64n - 1n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[1] = true); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[7] = true); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); a['2'] = true; a[-1] = true; a[1.5] = true; a['x'] = true; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[1] = '9'); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(3); var r = (a[7] = '9'); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); a['2'] = '9'; a[-1] = '9'; a[1.5] = '9'; a['x'] = '9'; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array([5n, 6n]); try { a[0] = 1 } catch (e) { print(e.name, e.message) } try { a[9] = 1 } catch (e) { print(e.name, e.message) } try { a[-1] = 1 } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([5n, 6n]); try { a[0] = 0 } catch (e) { print(e.name, e.message) } try { a[9] = 0 } catch (e) { print(e.name, e.message) } try { a[-1] = 0 } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([5n, 6n]); try { a[0] = -0 } catch (e) { print(e.name, e.message) } try { a[9] = -0 } catch (e) { print(e.name, e.message) } try { a[-1] = -0 } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([5n, 6n]); try { a[0] = 1.5 } catch (e) { print(e.name, e.message) } try { a[9] = 1.5 } catch (e) { print(e.name, e.message) } try { a[-1] = 1.5 } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([5n, 6n]); try { a[0] = NaN } catch (e) { print(e.name, e.message) } try { a[9] = NaN } catch (e) { print(e.name, e.message) } try { a[-1] = NaN } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([5n, 6n]); try { a[0] = Infinity } catch (e) { print(e.name, e.message) } try { a[9] = Infinity } catch (e) { print(e.name, e.message) } try { a[-1] = Infinity } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(0); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(1); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(5); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array('3'); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(true); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(undefined); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(null); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(NaN); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(2.7); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(-0); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([0n, , 2n]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array({length: 2, 0: 5n, 1: 6n}); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array({length: 2}); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array({length: 1, 0: 1}); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array({}); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new BigInt64Array([-1n, 2n])); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new BigUint64Array([2n ** 64n - 1n, 2n])); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new Uint8Array(2)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new Float64Array(1)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new ArrayBuffer(16)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new ArrayBuffer(0)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new ArrayBuffer(8)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new ArrayBuffer(12)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new ArrayBuffer(7)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(new DataView(new ArrayBuffer(8))); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(-1); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(2 ** 53); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(1e10); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array('abc'); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([undefined]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([null]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([1]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(['x']); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([true, false]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 1]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 70n]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(Symbol()); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 8); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 0); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 4); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 16); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 24); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, -8); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 8, 1); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 8, 0); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 8, 2); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 0, 2); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 0, 3); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 0, -1); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, undefined, 1); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 0, undefined); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, '8'); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b, 1.5); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var a = new BigInt64Array(b, 8, 2); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(20); var a = new BigInt64Array(b, 8); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(20); var a = new BigInt64Array(b, 16); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(20); var a = new BigInt64Array(b, 0, 2); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(20); var a = new BigInt64Array(b, 8, 1); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(0); var a = new BigInt64Array(b, 0); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(0); var a = new BigInt64Array(b, 8); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var a = BigInt64Array(1); print(a) } catch (e) { print(e) }
try { var a = new BigInt64Array(); print(a.length, a.byteLength, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigInt64Array(0); print(a.length, a[0], a + '', '0' in a) } catch (e) { print(e) }
try { var a = new BigInt64Array(2 ** 40) } catch (e) { print(e) }
try { var a = new BigInt64Array(1 << 21); print(a.length, a.byteLength, a[a.length - 1]) } catch (e) { print(e) }
try { var a = new BigInt64Array(1 << 21); var b = new BigInt64Array(1 << 21); print(a.length + b.length) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); var c = new BigInt64Array(a); a[0] = 9n; print(a + '', c + '', c.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); var o = new BigUint64Array(a.buffer); a[0] = 9n; print(a + '', o + '', o.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new BigInt64Array([-1n, 2n ** 63n, 1n]); var o = new BigUint64Array(a); print(o + '', o.length) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n]); try { new Uint8Array(a) } catch (e) { print(e.name, e.message) } try { new Float64Array(a) } catch (e) { print(e.name, e.message) } try { new BigInt64Array(new Int32Array(1)) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var rb = new ArrayBuffer(8, {maxByteLength: 64}); var a = new BigInt64Array(rb); rb.resize(0); try { new BigInt64Array(a) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b); var u8 = new Uint8Array(b); a[0] = 0x0102030405060708n; a[1] = -2n; print(u8 + '') } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b); var u8 = new Uint8Array(b); u8.set([1, 2, 3, 4, 5, 6, 7, 8, 255, 255, 255, 255, 255, 255, 255, 255]); print(a[0], a[1], a + '') } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b); var u32 = new Uint32Array(b); a[0] = 0x1122334455667788n; print(u32[0].toString(16), u32[1].toString(16)); u32[0] = 1; u32[1] = 0x80000000; print(a[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b); var f = new Float64Array(b); f[0] = 1; f[1] = -0; print(a[0], a[1]); a[0] = 0x4000000000000000n; print(f[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b); var u16 = new Uint16Array(b); u16[3] = 0xffff; print(a[0], a + ''); a[1] = 0x0001000200030004n; print(u16[4], u16[5], u16[6], u16[7]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var a = new BigInt64Array(b, 8, 2); var all = new BigInt64Array(b); a[0] = 11n; a[1] = 22n; print(all + ''); all[0] = 5n; all[3] = 6n; print(a + '', a.byteOffset, a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var x = new BigInt64Array(b); var y = new BigUint64Array(b); x[2] = 77n; print(y[2], x[2] === y[2], x.buffer === y.buffer); y[2] = -77n; print(x[2]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigInt64Array(b); var d = new DataView(b); a[0] = 0x0102030405060708n; print(d.getUint8(0), d.getUint8(7), d.getUint32(0, true), d.getUint32(4, true)); d.setUint8(0, 0xff); print(a[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var a = new BigInt64Array(b); var c = new BigInt64Array(b); a[0] = 3n; c[0] = 4n; print(a[0], c[0], a === c) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigInt64Array(rb); var f = new BigInt64Array(rb, 0, 2); var o = new BigInt64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(0); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigInt64Array(rb); var f = new BigInt64Array(rb, 0, 2); var o = new BigInt64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(7); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigInt64Array(rb); var f = new BigInt64Array(rb, 0, 2); var o = new BigInt64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(8); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigInt64Array(rb); var f = new BigInt64Array(rb, 0, 2); var o = new BigInt64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(15); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigInt64Array(rb); var f = new BigInt64Array(rb, 0, 2); var o = new BigInt64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(16); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigInt64Array(rb); var f = new BigInt64Array(rb, 0, 2); var o = new BigInt64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(24); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(8, {maxByteLength: 64}); var t = new BigInt64Array(rb); t[0] = 5n; rb.resize(32); print(t.length, t[3], t[4]); t[3] = 9n; print(t + ''); rb.resize(8); print(t + '', t[3]) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var f = new BigInt64Array(rb, 0, 2); rb.resize(8); f[0] = 1n; f[5] = 2n; print(f.length, f[0], f[1]); try { f[0] = 1 } catch (e) { print(e.name, e.message) } rb.resize(16); print(f.length, f[0], f[1]) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(a[0], a[1], a[2], a[3], a[-1], a[1.5], a['1'], a['01'], a['1.0'], a[-0], a['-0'], a[NaN], a[Infinity], a[2 ** 32], a[4294967295], a[true], a[null]) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(0 in a, 2 in a, 3 in a, -1 in a, '1' in a, 1.5 in a, 'length' in a, 'foo' in a, delete a[0], delete a[7], delete a.foo, a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n]); a.foo = 5; a[3] = 4n; print(a.foo, a[3], a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); var r = []; for (var x of a) r.push(typeof x + x); print(r.join()) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); var s = [...a]; print(s.length, typeof s[0], s + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); var s = Array.from(a); print(s.length, typeof s[0], s + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n]); var [x, y, z] = a; print(typeof x, x, y, z) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n]); var r = []; for (var [i, v] of a.entries()) r.push(i + ':' + v); print(r.join()); r = []; for (var k of a.keys()) r.push(k); for (var v of a.values()) r.push(v); print(r.join()) } catch (e) { print(e) }
try { var a = new BigInt64Array([5n, 6n]); print(a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, typeof a.buffer, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n]); a.length = 5; a.byteLength = 1; a.BYTES_PER_ELEMENT = 3; print(a.length, a.byteLength, a.BYTES_PER_ELEMENT) } catch (e) { print(e) }
try { 'use strict'; var a = new BigInt64Array([1n]); try { a.length = 5 } catch (e) { print(e.name) } print(a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array([7n, 2n]); print(a[0] + a[1], a[0] * a[1], a[0] - a[1], a[0] / a[1], a[0] % a[1], a[0] ** a[1], a[0] > a[1], a[0] === 7n, a[0] == 7, a[0] < 8, -a[0], typeof (a[0] + 1n)) } catch (e) { print(e) }
try { var a = new BigInt64Array([7n]); a[0]++; a[0] += 3n; a[0] *= 2n; a[0] <<= 2n; a[0]--; print(a[0]); try { a[0] += 1 } catch (e) { print(e.name, e.message) } try { a[0] = a[0] + 1 } catch (e) { print(e.name, e.message) } print(a[0]) } catch (e) { print(e) }
try { var a = new BigInt64Array([7n]); a[0] = a[0] * 2n ** 62n; print(a[0]); a[0] = a[0] * 2n; print(a[0]); a[0] = a[0] * 2n; print(a[0]) } catch (e) { print(e) }
try { var a = new BigInt64Array(2); a[0] = 2n ** 63n - 1n; a[0] += 1n; a[1] = -(2n ** 63n); a[1] -= 1n; print(a[0], a[1], a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n]); var s = 0n; for (var i = 0; i < a.length; i++) s += a[i]; print(s, a[0] ? 't' : 'f', !a[0], a[0] && 'and', 0n || a[0]) } catch (e) { print(e) }
try { var a = new BigInt64Array([0n, 1n]); print(a[0] ? 't' : 'f', a[1] ? 't' : 'f', a[0] == 0, a[0] === 0, Object.is(a[1], 1n), String(a[1]), a[1].toString(), a[1] + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n]); var o = {}; o[a[0]] = 'x'; print(o[1], Object.keys(o).join(), [10, 20, 30][a[1]], 'abc'[a[0]]) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n]); print(a + '', String(a), '' + a, `${a}`, a == '1,2', a.toString()) } catch (e) { print(e) }
try { var a = new BigInt64Array(0); print(a + '', '[' + a + ']', a.length) } catch (e) { print(e) }
try { var a = new BigInt64Array(3); print(a + '', a[0], a[1] === 0n) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n]); var n = new Uint8Array([9, 8]); n[0] = a; n[1] = '' + a; print(n[0], n[1]) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 0n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([0n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = -1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([-1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 255n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([255n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 256n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([256n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 65535n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([65535n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 4294967295n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([4294967295n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 4294967296n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([4294967296n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 31n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 31n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 32n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 32n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 53n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 53n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 62n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 62n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 63n - 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 63n - 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 63n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 63n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 63n + 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 63n + 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = -(2n ** 63n); print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([-(2n ** 63n)]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = -(2n ** 63n) - 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([-(2n ** 63n) - 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 64n - 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 64n - 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 64n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 64n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 64n + 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 64n + 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = -(2n ** 64n); print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([-(2n ** 64n)]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = -(2n ** 64n) + 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([-(2n ** 64n) + 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 65n + 7n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 65n + 7n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 128n - 1n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 128n - 1n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = -(2n ** 200n) - 3n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([-(2n ** 200n) - 3n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 2n ** 200n + 3n; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 200n + 3n]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 0x7fffffffffffffffn; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([0x7fffffffffffffffn]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 0xffffffffffffffffn; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([0xffffffffffffffffn]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = true; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([true]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = false; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([false]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '12'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['12']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = ' 7 '; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([' 7 ']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '0x10'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['0x10']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '0b101'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['0b101']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '0o17'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['0o17']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '-5'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['-5']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '+5'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['+5']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = ''; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '  '; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['  ']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '18446744073709551615'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['18446744073709551615']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '18446744073709551616'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['18446744073709551616']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '-9223372036854775809'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['-9223372036854775809']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '9223372036854775808'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['9223372036854775808']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '1e3'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['1e3']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '1.5'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['1.5']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 'abc'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['abc']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '0x'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['0x']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '-0x10'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['-0x10']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '12n'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['12n']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '1_0'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['1_0']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '\n42\t'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['\n42\t']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = '00012'; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(['00012']); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 1; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([1]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 0; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([0]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = -0; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([-0]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = 1.5; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([1.5]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = NaN; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([NaN]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = Infinity; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([Infinity]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = undefined; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([undefined]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = null; print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([null]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = Symbol(); print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([Symbol()]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[1] = Symbol('x'); print(a[0], a[1], typeof a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([Symbol('x')]); print(a[0], typeof a[0], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[1] = 0n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[7] = 0n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); a['2'] = 0n; a[-1] = 0n; a[1.5] = 0n; a['x'] = 0n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[1] = 5n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[7] = 5n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); a['2'] = 5n; a[-1] = 5n; a[1.5] = 5n; a['x'] = 5n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[1] = -5n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[7] = -5n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); a['2'] = -5n; a[-1] = -5n; a[1.5] = -5n; a['x'] = -5n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[1] = 2n ** 63n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[7] = 2n ** 63n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); a['2'] = 2n ** 63n; a[-1] = 2n ** 63n; a[1.5] = 2n ** 63n; a['x'] = 2n ** 63n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[1] = 2n ** 64n - 1n); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[7] = 2n ** 64n - 1n); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); a['2'] = 2n ** 64n - 1n; a[-1] = 2n ** 64n - 1n; a[1.5] = 2n ** 64n - 1n; a['x'] = 2n ** 64n - 1n; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[1] = true); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[7] = true); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); a['2'] = true; a[-1] = true; a[1.5] = true; a['x'] = true; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[1] = '9'); print(typeof r, r, a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(3); var r = (a[7] = '9'); print(typeof r, r, a + '', a[7], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); a['2'] = '9'; a[-1] = '9'; a[1.5] = '9'; a['x'] = '9'; print(a + '', a[-1], a[1.5], a.x, a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array([5n, 6n]); try { a[0] = 1 } catch (e) { print(e.name, e.message) } try { a[9] = 1 } catch (e) { print(e.name, e.message) } try { a[-1] = 1 } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([5n, 6n]); try { a[0] = 0 } catch (e) { print(e.name, e.message) } try { a[9] = 0 } catch (e) { print(e.name, e.message) } try { a[-1] = 0 } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([5n, 6n]); try { a[0] = -0 } catch (e) { print(e.name, e.message) } try { a[9] = -0 } catch (e) { print(e.name, e.message) } try { a[-1] = -0 } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([5n, 6n]); try { a[0] = 1.5 } catch (e) { print(e.name, e.message) } try { a[9] = 1.5 } catch (e) { print(e.name, e.message) } try { a[-1] = 1.5 } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([5n, 6n]); try { a[0] = NaN } catch (e) { print(e.name, e.message) } try { a[9] = NaN } catch (e) { print(e.name, e.message) } try { a[-1] = NaN } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([5n, 6n]); try { a[0] = Infinity } catch (e) { print(e.name, e.message) } try { a[9] = Infinity } catch (e) { print(e.name, e.message) } try { a[-1] = Infinity } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array(0); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(1); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(5); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array('3'); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(true); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(undefined); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(null); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(NaN); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(2.7); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(-0); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n, 3n]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([0n, , 2n]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array({length: 2, 0: 5n, 1: 6n}); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array({length: 2}); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array({length: 1, 0: 1}); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array({}); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new BigInt64Array([-1n, 2n])); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new BigUint64Array([2n ** 64n - 1n, 2n])); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new Uint8Array(2)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new Float64Array(1)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new ArrayBuffer(16)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new ArrayBuffer(0)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new ArrayBuffer(8)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new ArrayBuffer(12)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new ArrayBuffer(7)); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(new DataView(new ArrayBuffer(8))); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(-1); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(2 ** 53); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(1e10); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array('abc'); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([undefined]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([null]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([1]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(['x']); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([true, false]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 1]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array([2n ** 70n]); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(Symbol()); print(a.length, a.byteLength, a.byteOffset, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 8); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 0); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 4); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 16); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 24); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, -8); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 8, 1); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 8, 0); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 8, 2); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 0, 2); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 0, 3); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 0, -1); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, undefined, 1); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 0, undefined); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, '8'); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b, 1.5); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var a = new BigUint64Array(b, 8, 2); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(20); var a = new BigUint64Array(b, 8); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(20); var a = new BigUint64Array(b, 16); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(20); var a = new BigUint64Array(b, 0, 2); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(20); var a = new BigUint64Array(b, 8, 1); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(0); var a = new BigUint64Array(b, 0); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(0); var a = new BigUint64Array(b, 8); print(a.length, a.byteLength, a.byteOffset, a.buffer === b) } catch (e) { print(e) }
try { var a = BigUint64Array(1); print(a) } catch (e) { print(e) }
try { var a = new BigUint64Array(); print(a.length, a.byteLength, '[' + (a + '') + ']') } catch (e) { print(e) }
try { var a = new BigUint64Array(0); print(a.length, a[0], a + '', '0' in a) } catch (e) { print(e) }
try { var a = new BigUint64Array(2 ** 40) } catch (e) { print(e) }
try { var a = new BigUint64Array(1 << 21); print(a.length, a.byteLength, a[a.length - 1]) } catch (e) { print(e) }
try { var a = new BigUint64Array(1 << 21); var b = new BigUint64Array(1 << 21); print(a.length + b.length) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n, 3n]); var c = new BigUint64Array(a); a[0] = 9n; print(a + '', c + '', c.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n, 3n]); var o = new BigInt64Array(a.buffer); a[0] = 9n; print(a + '', o + '', o.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new BigUint64Array([-1n, 2n ** 63n, 1n]); var o = new BigInt64Array(a); print(o + '', o.length) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n]); try { new Uint8Array(a) } catch (e) { print(e.name, e.message) } try { new Float64Array(a) } catch (e) { print(e.name, e.message) } try { new BigUint64Array(new Int32Array(1)) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var rb = new ArrayBuffer(8, {maxByteLength: 64}); var a = new BigUint64Array(rb); rb.resize(0); try { new BigUint64Array(a) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b); var u8 = new Uint8Array(b); a[0] = 0x0102030405060708n; a[1] = -2n; print(u8 + '') } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b); var u8 = new Uint8Array(b); u8.set([1, 2, 3, 4, 5, 6, 7, 8, 255, 255, 255, 255, 255, 255, 255, 255]); print(a[0], a[1], a + '') } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b); var u32 = new Uint32Array(b); a[0] = 0x1122334455667788n; print(u32[0].toString(16), u32[1].toString(16)); u32[0] = 1; u32[1] = 0x80000000; print(a[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b); var f = new Float64Array(b); f[0] = 1; f[1] = -0; print(a[0], a[1]); a[0] = 0x4000000000000000n; print(f[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b); var u16 = new Uint16Array(b); u16[3] = 0xffff; print(a[0], a + ''); a[1] = 0x0001000200030004n; print(u16[4], u16[5], u16[6], u16[7]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var a = new BigUint64Array(b, 8, 2); var all = new BigUint64Array(b); a[0] = 11n; a[1] = 22n; print(all + ''); all[0] = 5n; all[3] = 6n; print(a + '', a.byteOffset, a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var x = new BigUint64Array(b); var y = new BigInt64Array(b); x[2] = 77n; print(y[2], x[2] === y[2], x.buffer === y.buffer); y[2] = -77n; print(x[2]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new BigUint64Array(b); var d = new DataView(b); a[0] = 0x0102030405060708n; print(d.getUint8(0), d.getUint8(7), d.getUint32(0, true), d.getUint32(4, true)); d.setUint8(0, 0xff); print(a[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var a = new BigUint64Array(b); var c = new BigUint64Array(b); a[0] = 3n; c[0] = 4n; print(a[0], c[0], a === c) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigUint64Array(rb); var f = new BigUint64Array(rb, 0, 2); var o = new BigUint64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(0); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigUint64Array(rb); var f = new BigUint64Array(rb, 0, 2); var o = new BigUint64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(7); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigUint64Array(rb); var f = new BigUint64Array(rb, 0, 2); var o = new BigUint64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(8); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigUint64Array(rb); var f = new BigUint64Array(rb, 0, 2); var o = new BigUint64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(15); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigUint64Array(rb); var f = new BigUint64Array(rb, 0, 2); var o = new BigUint64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(16); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var t = new BigUint64Array(rb); var f = new BigUint64Array(rb, 0, 2); var o = new BigUint64Array(rb, 8); for (var i = 0; i < t.length; ++i) t[i] = BigInt(i + 1); rb.resize(24); print(t.length, f.length, o.length, t[0], t[1], t[2], f[0], f[1], o[0], o[1]); try { print(f.byteLength, f.byteOffset) } catch (e) { print(e) } print(t + '') } catch (e) { print(e) }
try { var rb = new ArrayBuffer(8, {maxByteLength: 64}); var t = new BigUint64Array(rb); t[0] = 5n; rb.resize(32); print(t.length, t[3], t[4]); t[3] = 9n; print(t + ''); rb.resize(8); print(t + '', t[3]) } catch (e) { print(e) }
try { var rb = new ArrayBuffer(16, {maxByteLength: 64}); var f = new BigUint64Array(rb, 0, 2); rb.resize(8); f[0] = 1n; f[5] = 2n; print(f.length, f[0], f[1]); try { f[0] = 1 } catch (e) { print(e.name, e.message) } rb.resize(16); print(f.length, f[0], f[1]) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n, 3n]); print(a[0], a[1], a[2], a[3], a[-1], a[1.5], a['1'], a['01'], a['1.0'], a[-0], a['-0'], a[NaN], a[Infinity], a[2 ** 32], a[4294967295], a[true], a[null]) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n, 3n]); print(0 in a, 2 in a, 3 in a, -1 in a, '1' in a, 1.5 in a, 'length' in a, 'foo' in a, delete a[0], delete a[7], delete a.foo, a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n]); a.foo = 5; a[3] = 4n; print(a.foo, a[3], a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n, 3n]); var r = []; for (var x of a) r.push(typeof x + x); print(r.join()) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n, 3n]); var s = [...a]; print(s.length, typeof s[0], s + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n, 3n]); var s = Array.from(a); print(s.length, typeof s[0], s + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n]); var [x, y, z] = a; print(typeof x, x, y, z) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n]); var r = []; for (var [i, v] of a.entries()) r.push(i + ':' + v); print(r.join()); r = []; for (var k of a.keys()) r.push(k); for (var v of a.values()) r.push(v); print(r.join()) } catch (e) { print(e) }
try { var a = new BigUint64Array([5n, 6n]); print(a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, typeof a.buffer, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n]); a.length = 5; a.byteLength = 1; a.BYTES_PER_ELEMENT = 3; print(a.length, a.byteLength, a.BYTES_PER_ELEMENT) } catch (e) { print(e) }
try { 'use strict'; var a = new BigUint64Array([1n]); try { a.length = 5 } catch (e) { print(e.name) } print(a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array([7n, 2n]); print(a[0] + a[1], a[0] * a[1], a[0] - a[1], a[0] / a[1], a[0] % a[1], a[0] ** a[1], a[0] > a[1], a[0] === 7n, a[0] == 7, a[0] < 8, -a[0], typeof (a[0] + 1n)) } catch (e) { print(e) }
try { var a = new BigUint64Array([7n]); a[0]++; a[0] += 3n; a[0] *= 2n; a[0] <<= 2n; a[0]--; print(a[0]); try { a[0] += 1 } catch (e) { print(e.name, e.message) } try { a[0] = a[0] + 1 } catch (e) { print(e.name, e.message) } print(a[0]) } catch (e) { print(e) }
try { var a = new BigUint64Array([7n]); a[0] = a[0] * 2n ** 62n; print(a[0]); a[0] = a[0] * 2n; print(a[0]); a[0] = a[0] * 2n; print(a[0]) } catch (e) { print(e) }
try { var a = new BigUint64Array(2); a[0] = 2n ** 63n - 1n; a[0] += 1n; a[1] = -(2n ** 63n); a[1] -= 1n; print(a[0], a[1], a + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n]); var s = 0n; for (var i = 0; i < a.length; i++) s += a[i]; print(s, a[0] ? 't' : 'f', !a[0], a[0] && 'and', 0n || a[0]) } catch (e) { print(e) }
try { var a = new BigUint64Array([0n, 1n]); print(a[0] ? 't' : 'f', a[1] ? 't' : 'f', a[0] == 0, a[0] === 0, Object.is(a[1], 1n), String(a[1]), a[1].toString(), a[1] + '') } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n]); var o = {}; o[a[0]] = 'x'; print(o[1], Object.keys(o).join(), [10, 20, 30][a[1]], 'abc'[a[0]]) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n]); print(a + '', String(a), '' + a, `${a}`, a == '1,2', a.toString()) } catch (e) { print(e) }
try { var a = new BigUint64Array(0); print(a + '', '[' + a + ']', a.length) } catch (e) { print(e) }
try { var a = new BigUint64Array(3); print(a + '', a[0], a[1] === 0n) } catch (e) { print(e) }
try { var a = new BigUint64Array([1n, 2n]); var n = new Uint8Array([9, 8]); n[0] = a; n[1] = '' + a; print(n[0], n[1]) } catch (e) { print(e) }
try { var a = new Int8Array(2); try { a[0] = 1n } catch (e) { print(e.name, e.message) } try { a[9] = 1n } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { try { new Int8Array([1n]) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var a = new Uint8Array(2); try { a[0] = 1n } catch (e) { print(e.name, e.message) } try { a[9] = 1n } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { try { new Uint8Array([1n]) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(2); try { a[0] = 1n } catch (e) { print(e.name, e.message) } try { a[9] = 1n } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { try { new Uint8ClampedArray([1n]) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var a = new Int16Array(2); try { a[0] = 1n } catch (e) { print(e.name, e.message) } try { a[9] = 1n } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { try { new Int16Array([1n]) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var a = new Uint32Array(2); try { a[0] = 1n } catch (e) { print(e.name, e.message) } try { a[9] = 1n } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { try { new Uint32Array([1n]) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var a = new Float32Array(2); try { a[0] = 1n } catch (e) { print(e.name, e.message) } try { a[9] = 1n } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { try { new Float32Array([1n]) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var a = new Float64Array(2); try { a[0] = 1n } catch (e) { print(e.name, e.message) } try { a[9] = 1n } catch (e) { print(e.name, e.message) } print(a + '') } catch (e) { print(e) }
try { try { new Float64Array([1n]) } catch (e) { print(e.name, e.message) } } catch (e) { print(e) }
try { var a = new BigInt64Array(1); var b = new BigUint64Array(1); print(a.BYTES_PER_ELEMENT, b.BYTES_PER_ELEMENT, a.length + b.length) } catch (e) { print(e) }
try { var a = [new BigInt64Array(2), new BigUint64Array(2)]; a[0][0] = -1n; a[1][0] = -1n; print(a[0][0], a[1][0], a[0] + '', a[1] + '') } catch (e) { print(e) }
try { function f(t) { t[0] = 2n ** 63n; return t[0] } print(f(new BigInt64Array(1)), f(new BigUint64Array(1))) } catch (e) { print(e) }
try { function f(t, v) { try { t[0] = v; return String(t[0]) } catch (e) { return e.name } } var t = new BigInt64Array(1); print(f(t, 1n), f(t, 1), f(t, 'x'), f(t, true), f(t, 2n ** 64n + 3n)) } catch (e) { print(e) }
try { var big = new BigInt64Array(1 << 20); big[big.length - 1] = 5n; print(big.length, big[big.length - 1], big[0]) } catch (e) { print(e) }
try { var a = new BigInt64Array(4); for (var i = 0; i < 4; i++) a[i] = BigInt(i * i) - 2n; print(a + ''); var s = 0n; for (var i = 0; i < a.length; i++) s += a[i]; print(s) } catch (e) { print(e) }
try { var a = new BigUint64Array(4); for (var i = 0; i < 4; i++) a[i] = BigInt(i) - 2n; print(a + '') } catch (e) { print(e) }
try { var a = new BigInt64Array(2), b = new BigInt64Array(2); a[0] = 1n; b[0] = 1n; print(a[0] === b[0], a === b, a == b) } catch (e) { print(e) }
try { var a = new BigInt64Array([3n]); var c = a; c[0] = 8n; print(a[0], c === a) } catch (e) { print(e) }
try { var a = new BigInt64Array(1); var m = new Map(); m.set(a[0], 'zero'); a[0] = 5n; m.set(a[0], 'five'); print(m.get(0n), m.get(5n), m.size) } catch (e) { print(e) }
try { var a = new BigInt64Array([2n, 5n]); print(BigInt.asIntN(8, a[1] * 100n), BigInt.asUintN(64, a[0] - 5n), BigInt.asIntN(64, 2n ** 64n - 1n)) } catch (e) { print(e) }
try { var a = new BigInt64Array([2n ** 53n, 2n ** 53n + 1n]); print(Number(a[0]), Number(a[1]), parseInt(a[1]), isNaN(Number(a[0]))) } catch (e) { print(e) }
try { var n = new Uint8Array(2); try { n.set(new BigInt64Array(1)) } catch (e) { print(e.name, e.message) } try { n.set(new BigUint64Array(1)) } catch (e) { print(e.name, e.message) } try { n.fill(1n) } catch (e) { print(e.name, e.message) } print(n + '') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n]); var n = new Uint8Array([9]); print(Object.is(a[0], 1n), Object.is(a[0], 2n), Object.is(0n, -0n), Object.is(2n ** 70n, 2n ** 70n), n.hasOwnProperty('0'), n.hasOwnProperty(1), a.hasOwnProperty(1), a.hasOwnProperty(2), a.propertyIsEnumerable(0), a.propertyIsEnumerable(2), n.propertyIsEnumerable(0)) } catch (e) { print(e) }
try { var a = new BigInt64Array([10n]); print(a[0].toString(2), a[0].toString(16)) } catch (e) { print(e) }
try { var a = new BigInt64Array([3n, 1n, 2n]); var r = a.entries(); print(r, a) } catch (e) { print(e) }
try { var a = new BigInt64Array([3n, 1n, 2n]); var r = a.keys(); print(r, a) } catch (e) { print(e) }
try { var a = new BigInt64Array([3n, 1n, 2n]); var r = a.values(); print(r, a) } catch (e) { print(e) }
try { var a = new BigInt64Array([3n, 1n, 2n]); var r = a.toString(); print(r, a) } catch (e) { print(e) }
try { var a = new BigInt64Array([3n, 1n, 2n]); var r = a.valueOf(); print(r, a) } catch (e) { print(e) }
try { var a = new BigInt64Array([3n, 1n, 2n]); var r = a.hasOwnProperty('0'); print(r, a) } catch (e) { print(e) }
try { var a = new BigUint64Array([3n, 1n, 2n]); var r = a.entries(); print(r, a) } catch (e) { print(e) }
try { var a = new BigUint64Array([3n, 1n, 2n]); var r = a.keys(); print(r, a) } catch (e) { print(e) }
try { var a = new BigUint64Array([3n, 1n, 2n]); var r = a.values(); print(r, a) } catch (e) { print(e) }
try { var a = new BigUint64Array([3n, 1n, 2n]); var r = a.toString(); print(r, a) } catch (e) { print(e) }
try { var a = new BigUint64Array([3n, 1n, 2n]); var r = a.valueOf(); print(r, a) } catch (e) { print(e) }
try { var a = new BigUint64Array([3n, 1n, 2n]); var r = a.hasOwnProperty('0'); print(r, a) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Object.assign({}, a)) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Object.getOwnPropertyDescriptor(a, 0).value) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Object.getOwnPropertyDescriptor(a, 0).writable) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Object.getOwnPropertyDescriptor(a, 5)) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(new Set(a).size) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(new Map([[1, a]]).get(1) === a) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print([].concat(a).length) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Reflect.set(a, 1, 5n)) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Reflect.getPrototypeOf(a) === null) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Array.isArray(a)) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(ArrayBuffer.isView(a)) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(typeof a) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Number(a[0])) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Array.from(a, function (x) { return x * 2n }).join()) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Array.from({length: 2}, function (x, i) { return a[i] }).join()) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Object.fromEntries([[1, a[0]]])[1]) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print([...a.entries()].join()) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print([...a.keys()].join()) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print([...a.values()].join()) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Array.from(a.entries()).length) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(Object.groupBy(a, function (x) { return x > 1n ? 'big' : 'small' }).big.length) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(isNaN(a[0])) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(parseInt(a[0])) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(BigInt(a[0]) === a[0]) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(BigInt.asUintN(64, a[0] - 5n)) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(a[0] + 1) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(a[0] | 0) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(+a[0]) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(a[0] >>> 1n) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(~a[0]) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(a[0] < 1.5) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(a[0] == '1') } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(new Array(a.length).fill(0n).join()) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(delete a[1]) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(a.hasOwnProperty(1)) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print(1 in a) } catch (e) { print(e) }
try { var a = new BigInt64Array([1n, 2n, 3n]); print('1' in a) } catch (e) { print(e) }
