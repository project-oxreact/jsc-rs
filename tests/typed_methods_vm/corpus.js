// Programs for the typed array method differential tests. Every line is independent and
// prints what the pinned native shell prints; tests/typed_methods_vm.rs compares both shells with
// it and with its recorded output, corpus.golden.
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Int8Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Int8Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(9)) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(0), 8); a.set(new Int8Array(0), 9) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(2), 7) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int8Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int8Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int8Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int8Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int8Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int8Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int8Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int8Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int8Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int8Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Int8Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Uint8Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Uint8Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(9)) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(0), 8); a.set(new Uint8Array(0), 9) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(2), 7) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint8Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint8Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint8Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint8Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Uint8Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Uint8ClampedArray(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(9)) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(0), 8); a.set(new Uint8ClampedArray(0), 9) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8ClampedArray(2), 7) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8ClampedArray(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8ClampedArray(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8ClampedArray(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8ClampedArray(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8ClampedArray(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint8ClampedArray(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint8ClampedArray(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint8ClampedArray(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint8ClampedArray(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint8ClampedArray(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Uint8ClampedArray(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Int16Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Int16Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(9)) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(0), 8); a.set(new Int16Array(0), 9) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(2), 7) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int16Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int16Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int16Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int16Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int16Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int16Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int16Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int16Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int16Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int16Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Int16Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Int16Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Uint16Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Uint16Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(9)) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(0), 8); a.set(new Uint16Array(0), 9) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint16Array(2), 7) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint16Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint16Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint16Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint16Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint16Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint16Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint16Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint16Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint16Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint16Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Uint16Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Uint16Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Int32Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Int32Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(9)) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(0), 8); a.set(new Int32Array(0), 9) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int32Array(2), 7) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int32Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int32Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int32Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int32Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int32Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Int32Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int32Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int32Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int32Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Int32Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Int32Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Uint32Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Uint32Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(9)) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(0), 8); a.set(new Uint32Array(0), 9) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint32Array(2), 7) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint32Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint32Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint32Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint32Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint32Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Uint32Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint32Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint32Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint32Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Uint32Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Uint32Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Float16Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Float16Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(9)) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(0), 8); a.set(new Float16Array(0), 9) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float16Array(2), 7) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float16Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float16Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float16Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float16Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float16Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float16Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float16Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float16Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float16Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float16Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Float16Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Float16Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Float32Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Float32Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(9)) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(0), 8); a.set(new Float32Array(0), 9) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(2), 7) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float32Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float32Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float32Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float32Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float32Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float32Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float32Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float32Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float32Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float32Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Float32Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(300) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-129) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(65536.5) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(2 ** 31) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(NaN) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(Infinity) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(-0) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill('7') === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(true) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(null) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill([3]) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill(1e21) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, undefined, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 0, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 2, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -3, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 100, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 1.9, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, NaN, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, 1.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, -Infinity, '4'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.fill(9, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.fill() + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(undefined, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(0, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-3, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(100, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 100); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-1.9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -1.9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin('2', 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(NaN, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, NaN); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(-Infinity, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, -Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(null, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, null); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(true, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, true); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin([], 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, []); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin({}, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, {}); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(8, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(7, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 7); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(9, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(2, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.copyWithin(1, 4, 9); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 3, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(3, 0, undefined) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(2, 0, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 2, 6) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 1, 1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(-2, 0, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, -3, -1) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(5, 2, 4) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(0, 7, 3) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(6, 0, 100) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin(1, 2) === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.copyWithin() === a, a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, undefined); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 0); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 2); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -3); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 100); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -1.9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, '2'); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, NaN); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, -Infinity); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, null); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, true); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, []); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, {}); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 8); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 7); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(1, 9); print(r + "", r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(); r[0] = 99; a[1] = 77; print(a + "", r + "", r.buffer === a.buffer, r.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.slice(2, 5); var q = r.slice(1); print(r + "", q + "", q.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(24); var u = new Uint8Array(b); for (var i = 0; i < 24; ++i) u[i] = i * 11; var a = new Float64Array(b, 8, 2); var r = a.slice(); print(r + "", new Uint8Array(r.buffer) + "", r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(undefined); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, undefined); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(0); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 0); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 2); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-3); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -3); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(100); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 100); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-1.9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -1.9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray('2'); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, '2'); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(NaN); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, NaN); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(-Infinity); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, -Infinity); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(null); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, null); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(true); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, true); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray([]); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, []); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray({}); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, {}); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(8); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 8); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(7); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 7); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(9); print(r + "", r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(1, 9); print(r + "", r.length, r.byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 5); r[0] = 99; a[3] = 77; print(a + "", r + "", r.buffer === a.buffer, r.byteOffset, a.subarray() !== a) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(2, 6).subarray(1, 3); r[1] = 55; print(a + "", r + "", r.byteOffset, r.length) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var r = a.subarray(); print(r + "", r.length, a.subarray(8) + "", a.subarray(8).length, a.subarray(9).length, a.subarray(3, 1).length) } catch (e) { print(e) }
try { var a = new Float64Array(0); print(a.subarray().length, a.slice().length, a.fill(1).length, a.copyWithin(0).length, a.set([])) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], undefined), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 0), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 2), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 5), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 6), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 7), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], 1.9), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], '1'), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], NaN), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], Infinity), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], -Infinity), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], null), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7], true), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([9, 8, 7]), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([]), a.set([], 8), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); print(a.set([], 9), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1.5, -1.5, "12", null, undefined, true, NaN, 300.7], 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1e21, -1e21, Infinity, -Infinity, 0.1, -0, 65536, 2 ** 32], 0); print(a + "", 1 / a[5]) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 3, 0: 4, 1: 5, 2: 6}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2, 0: "x", 1: [7]}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: "2", 0: 4}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: -1}, 2); a.set({length: NaN}, 2); a.set({}, 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 9}); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set({length: 2 ** 40}); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("98", 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set("", 8); a.set("abc"); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7); a.set(true); a.set(7, 8); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(7, 9) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(null) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(undefined, 1) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set() } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -1) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1], -0.5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set([1,2,3,4,5,6,7,8,9]) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Date(3)); a.set(new ArrayBuffer(4)); a.set(new DataView(new ArrayBuffer(4))); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, , 3]; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = [1, 2, 3]; m.length = 5; a.set(m, 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8ClampedArray([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Int32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float16Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float32Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([100, 200, 255, 3, -1]); print(a.set(s, 1), a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Float64Array([1.5, -2.5, 300.7, 70000.5, 0.1]); a.set(s, 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 4), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, undefined); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 4), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 4), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 4), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 4), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, 5); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 4), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, -1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 4), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, Infinity); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 4), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 6), '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a, '2'); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(2, 8), 0); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.subarray(0, 6), 2); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(a.slice(0, 6), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 0, 8), 0); print(a + "", new Uint8Array(a.buffer) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 1, 4), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Uint8Array(a.buffer, 2, 5)); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int8Array(a.buffer, 0, 5), 3); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float32Array(a.buffer, 0, 2), 1); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Int16Array(a.buffer, 0, 4), 2); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(a.buffer, 0, 1), 4); print(a + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(9)) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(0), 8); a.set(new Float64Array(0), 9) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); a.set(new Float64Array(2), 7) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, -1) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Uint8Array(3); a.set(s, 6) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float64Array(r); var s = a.subarray(1); var f = a.subarray(1, 3); for (var i = 0; i < a.length; ++i) a[i] = i + 1; print(a.length, s.length, f.length); r.resize(48); print(a.length, s.length, f.length, a + "", s.byteOffset); a.fill(7, 1, 3); a.copyWithin(0, 2, 4); print(a + "", s.length, f + ""); var c = a.slice(1, 4); r.resize(8); print(c + "", c.length, a.length, s.length, f.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float64Array(r, 8); var s = a.subarray(); r.resize(4); try { a.fill(1) } catch (e) { print(e) } try { a.copyWithin(0, 1) } catch (e) { print(e) } try { a.slice() } catch (e) { print(e) } try { a.set([1]) } catch (e) { print(e) } try { a.set(new Uint8Array(1)) } catch (e) { print(e) } try { print(a.subarray().length) } catch (e) { print(e) } try { print(s.length, s.byteLength) } catch (e) { print(e) } r.resize(32); print(a.length, s.length); a.fill(3); print(a + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float64Array(r, 0, 4); var s = new Uint8Array(4); r.resize(3); try { s.set(a) } catch (e) { print(e) } try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1, 3).length) } catch (e) { print(e) } try { print(a.subarray(0, 0).length) } catch (e) { print(e) } r.resize(16); s.set(a); print(s + "") } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float64Array(r, 8, 1); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(1).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float64Array(r, 8); r.resize(4); try { print(a.subarray(0).length) } catch (e) { print(e) } try { print(a.subarray(0, 2).length) } catch (e) { print(e) } } catch (e) { print(e) }
try { var r = new ArrayBuffer(16, {maxByteLength: 64}); var a = new Float64Array(r, 8); var t = a.subarray(1); r.resize(16 + 16); print(t.length, t.byteOffset, a.length); r.resize(9); print(t.length, a.length, a.subarray(0).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float64Array(b), y = new Uint8Array(b), z = new Int16Array(b, 2, 4); y.fill(0x7f, 4, 12); x.fill(1, 1, 3); z.set([1, -2, 3], 1); print(x + "", y + "", z + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float64Array(b), y = new Uint8Array(b); for (var i = 0; i < 32; ++i) y[i] = i; x.copyWithin(1, 0); print(y + ""); x.copyWithin(0, 2); print(y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float64Array(b), y = new Float32Array(b); y.set([1.5, 2.5, 3.5], 2); x.set(y.subarray(1, 4), 1); print(x + "", y + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var x = new Float64Array(b), y = x.subarray(1); var z = y.subarray(1); z.fill(9); y[0] = 4; print(x + "", y.byteOffset, z.byteOffset, x.buffer === y.buffer, y.buffer === z.buffer) } catch (e) { print(e) }
try { var b = new ArrayBuffer(32); var d = new DataView(b); var x = new Float64Array(b); d.setUint8(0, 5); d.setUint8(1, 6); x.fill(1, 1); x.set([3], 0); print(d.getUint8(0), d.getUint8(1), d.getUint8(2), x.subarray(1, 2).byteOffset) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set(a, a.slice(1)); print(m.get(a) + "", m.size, m.has(a), a.set([1]), a.fill(2) === a) } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var m = new Map(); m.set("k", 1).set(a, 2); print(m.get("k"), m.get(a), a.subarray(1) + "", [1, 2, 3].fill(0, 1) + "", "hello".slice(1, 3), [1, 2, 3].slice(1) + "", [1, 2, 3, 4].copyWithin(0, 2) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var s = new Set(); s.add(a); print(s.has(a), s.size, "abc".slice(-1), a.slice(-1) + "") } catch (e) { print(e) }
try { var a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]); var o = [a, a.slice(), a.subarray()]; print(o[0] === a, o[1] === a, o[2] === a, o.slice(1).length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0, 0xc0, 0x7f, 2, 0, 0x80, 0x7f]); var f = new Float32Array(b, 0, 2); var s = f.slice(); print(new Uint8Array(s.buffer) + "", new Uint8Array(f.subarray(1).buffer) + ""); var c = new Float32Array(2); c.set(f); print(new Uint8Array(c.buffer) + ""); f.copyWithin(1, 0); print(u + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0, 0xc0, 0x7f, 2, 0, 0x80, 0x7f]); var f = new Float32Array(b, 0, 2); var d = new Float64Array(2); d.set(f); var g = new Float32Array(2); g.set(d); print(d + "", g + "", new Uint8Array(d.buffer) + "", new Uint8Array(g.buffer) + "") } catch (e) { print(e) }
try { var z = new Float32Array([-0, 0, 1]); var r = z.slice(); r.copyWithin(1, 0, 1); print(1 / r[0], 1 / r[1], 1 / z.subarray(0, 1)[0], 1 / new Float32Array(1).fill(-0)[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0, 0, 0, 0, 0, 0xf8, 0x7f, 2, 0, 0, 0, 0, 0, 0xf0, 0x7f]); var f = new Float64Array(b, 0, 2); var s = f.slice(); print(new Uint8Array(s.buffer) + "", new Uint8Array(f.subarray(1).buffer) + ""); var c = new Float64Array(2); c.set(f); print(new Uint8Array(c.buffer) + ""); f.copyWithin(1, 0); print(u + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0, 0, 0, 0, 0, 0xf8, 0x7f, 2, 0, 0, 0, 0, 0, 0xf0, 0x7f]); var f = new Float64Array(b, 0, 2); var d = new Float64Array(2); d.set(f); var g = new Float32Array(2); g.set(d); print(d + "", g + "", new Uint8Array(d.buffer) + "", new Uint8Array(g.buffer) + "") } catch (e) { print(e) }
try { var z = new Float64Array([-0, 0, 1]); var r = z.slice(); r.copyWithin(1, 0, 1); print(1 / r[0], 1 / r[1], 1 / z.subarray(0, 1)[0], 1 / new Float64Array(1).fill(-0)[0]) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0x7e, 2, 0x7c]); var f = new Float16Array(b, 0, 2); var s = f.slice(); print(new Uint8Array(s.buffer) + "", new Uint8Array(f.subarray(1).buffer) + ""); var c = new Float16Array(2); c.set(f); print(new Uint8Array(c.buffer) + ""); f.copyWithin(1, 0); print(u + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0x7e, 2, 0x7c]); var f = new Float16Array(b, 0, 2); var d = new Float64Array(2); d.set(f); var g = new Float32Array(2); g.set(d); print(d + "", g + "", new Uint8Array(d.buffer) + "", new Uint8Array(g.buffer) + "") } catch (e) { print(e) }
try { var z = new Float16Array([-0, 0, 1]); var r = z.slice(); r.copyWithin(1, 0, 1); print(1 / r[0], 1 / r[1], 1 / z.subarray(0, 1)[0], 1 / new Float16Array(1).fill(-0)[0]) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(4); a.set([300, -5, 1.5, 2.5]); print(a + ""); a.fill(0.5); print(a + ""); a.fill(254.5); print(a + ""); a.fill(255.5); print(a + ""); var u = new Uint8Array([300, -5, 1.5]); a.set(u); print(a + "") } catch (e) { print(e) }
try { var a = new Int8Array([1, 2, 3, 4]); var b = new Uint8ClampedArray(4); b.set(a); b.set(new Int8Array([-1, -2]), 2); print(b + ""); var c = new Uint8Array(4); c.set(new Int8Array([-1, -2, 3]), 1); print(c + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0, 0x80, 0x7f, 2, 0, 0x80, 0xff]); var f = new Float32Array(b, 0, 2); var d = new Float64Array(2); d.set(f); var g = new Float32Array(2); g.set(f); var h = new Float16Array(2); h.set(f); print(new Uint8Array(d.buffer) + "", new Uint8Array(g.buffer) + "", new Uint8Array(h.buffer) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0, 0, 0, 0, 0, 0xf0, 0x7f, 2, 0, 0, 0, 0, 0, 0xf0, 0xff]); var f = new Float64Array(b, 0, 2); var d = new Float64Array(2); d.set(f); var g = new Float32Array(2); g.set(f); var h = new Float16Array(2); h.set(f); print(new Uint8Array(d.buffer) + "", new Uint8Array(g.buffer) + "", new Uint8Array(h.buffer) + "") } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var u = new Uint8Array(b); u.set([1, 0x7c, 2, 0xfd]); var f = new Float16Array(b, 0, 2); var d = new Float64Array(2); d.set(f); var g = new Float32Array(2); g.set(f); var h = new Float16Array(2); h.set(f); print(new Uint8Array(d.buffer) + "", new Uint8Array(g.buffer) + "", new Uint8Array(h.buffer) + "") } catch (e) { print(e) }
try { print(({}).subarray(1)) } catch (e) { print(e) }
try { print([1, 2].subarray(1)) } catch (e) { print(e) }
try { print('abc'.subarray(1)) } catch (e) { print(e) }
try { print((5).subarray(1)) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).subarray(1)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).subarray(0)) } catch (e) { print(e) }
try { print(new Map().subarray(0)) } catch (e) { print(e) }
try { print(new Date(0).subarray(0)) } catch (e) { print(e) }
try { print(null.subarray(0)) } catch (e) { print(e) }
try { print(new DataView(new ArrayBuffer(4)).set(1)) } catch (e) { print(e) }
try { print(({}).set(1)) } catch (e) { print(e) }
try { print([1].set(1)) } catch (e) { print(e) }
try { print(new Set().set(1)) } catch (e) { print(e) }
try { print(new Map().set(1, 2).set(3, 4).size) } catch (e) { print(e) }
try { print(new Map().set()) } catch (e) { print(e) }
try { print('abc'.set(1)) } catch (e) { print(e) }
try { print((5).set(1)) } catch (e) { print(e) }
try { print([1, 2, 3, 4, 5].fill(7, 1, 3) + '') } catch (e) { print(e) }
try { print([1, 2, 3, 4, 5].copyWithin(0, 3) + '') } catch (e) { print(e) }
try { print([1, 2, 3, 4, 5].slice(1, -1) + '') } catch (e) { print(e) }
try { print('hello'.slice(1, -1)) } catch (e) { print(e) }
try { print('hello'.slice()) } catch (e) { print(e) }
