function show(l, f) { try { var r = f(); print(l, '=>', typeof r === 'string' ? r : JSON.stringify(r)); } catch (e) { print(l, '!!', e.name + ': ' + e.message); } }
function rab(n, m) { return new ArrayBuffer(n, { maxByteLength: m }); }
function evil(f, v) { return { valueOf() { f(); return v === undefined ? 1 : v; } }; }
show('define value detaches', () => { var b = new ArrayBuffer(8), a = new Uint8Array(b); return [Reflect.defineProperty(a, 0, { value: evil(() => b.transfer(), 3) }), a.length]; });
show('define value object', () => { var a = new Uint8Array(2); Object.defineProperty(a, 1, { value: { valueOf() { return 7; } } }); return Array.from(a); });
show('define value shrinks', () => { var b = rab(8, 16), a = new Uint8Array(b); var r = Reflect.defineProperty(a, 6, { value: evil(() => b.resize(4), 3) }); return [r, a.length]; });
show('define value grows', () => { var b = rab(4, 16), a = new Uint8Array(b); var r = Reflect.defineProperty(a, 2, { value: evil(() => b.resize(8), 9) }); return [r, a.length, a[2]]; });
show('define value throws', () => { var a = new Uint8Array(1); return Reflect.defineProperty(a, 0, { value: { valueOf() { throw new RangeError('boom'); } } }); });
show('define value symbol', () => Reflect.defineProperty(new Uint8Array(1), 0, { value: { valueOf() { return Symbol(); } } }));
show('define oob no conversion', () => { var n = 0; var r = Reflect.defineProperty(new Uint8Array(1), 5, { value: { valueOf() { n++; return 1; } } }); return [r, n]; });
show('define accessor no conversion', () => { var n = 0; try { Object.defineProperty(new Uint8Array(1), 0, { get() {}, value: { valueOf() { n++; } } }); } catch (e) { return [e.name, n]; } });
show('define nonwritable no conversion', () => { var n = 0; var r = Reflect.defineProperty(new Uint8Array(1), 0, { writable: false, value: { valueOf() { n++; return 1; } } }); return [r, n]; });
show('define bigint obj', () => { var a = new BigInt64Array(1); Object.defineProperty(a, 0, { value: { valueOf() { return 5n; } } }); return String(a[0]); });
show('define bigint number obj', () => { var a = new BigInt64Array(1); return Reflect.defineProperty(a, 0, { value: { valueOf() { return 5; } } }); });
show('define bigint detaches', () => { var b = new ArrayBuffer(16), a = new BigInt64Array(b); return [Reflect.defineProperty(a, 1, { value: { valueOf() { b.transfer(); return 5n; } } }), a.length]; });
show('define returns target', () => { var a = new Uint8Array(1); return Object.defineProperty(a, 0, { value: { valueOf() { return 2; } } }) === a; });
show('define float', () => { var a = new Float32Array(1); Object.defineProperty(a, 0, { value: { valueOf() { return 1.5; } } }); return a[0]; });
show('define string obj', () => { var a = new Uint8Array(1); Object.defineProperty(a, 0, { value: new String('9') }); return a[0]; });
show('define defineProperties obj', () => { var a = new Uint8Array(2); Object.defineProperties(a, { 0: { value: { valueOf() { return 3; } } } }); return Array.from(a); });
show('define value getter order', () => { var o = []; var a = new Uint8Array(1); Reflect.defineProperty(a, 0, { get value() { o.push('get'); return { valueOf() { o.push('conv'); return 1; } }; }, get writable() { o.push('w'); return true; } }); return o.join(); });
show('defineProperties detaches then second', () => { var b = new ArrayBuffer(8), a = new Uint8Array(b); try { Object.defineProperties(a, { 0: { value: evil(() => b.transfer(), 3) }, 1: { value: 4 } }); } catch (e) { return [e.name, e.message, a.length]; } });
show('defineProperties order', () => { var o = [], a = new Uint8Array(2); Object.defineProperties(a, { 0: { value: { valueOf() { o.push('c0'); return 1; } } }, 1: { get value() { o.push('g1'); return { valueOf() { o.push('c1'); return 2; } }; } } }); return [o.join(), Array.from(a)]; });
show('defineProperties reject before later conversion', () => { var n = 0, a = new Uint8Array(1); try { Object.defineProperties(a, { 0: { value: 1 }, 1: { value: { valueOf() { n++; return 1; } } } }); } catch (e) { return [e.message, n]; } });
show('define tracking grows', () => { var b = rab(2, 8), a = new Uint8Array(b); Reflect.defineProperty(a, 1, { value: evil(() => b.resize(6), 9) }); return [a.length, a[1]]; });
show('define non typed obj value', () => { var o = {}; Object.defineProperty(o, 'x', { value: { valueOf() { return 1; } } }); return typeof o.x; });
