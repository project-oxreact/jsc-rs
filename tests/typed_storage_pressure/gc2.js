function show(l, f) { try { var r = f(); print(l, '=>', typeof r === 'string' ? r : JSON.stringify(r)); } catch (e) { print(l, '!!', e.name + ': ' + e.message); } }
show('transfer chain small', () => { var b = new ArrayBuffer(1 << 8); for (var i = 0; i < 12; i++) b = b.transfer(); return b.byteLength; });
show('transfer chain resizable small', () => { var b = new ArrayBuffer(8, { maxByteLength: 1 << 10 }); for (var i = 0; i < 12; i++) b = b.transfer(i + 8); return [b.byteLength, b.maxByteLength]; });
show('transferToFixed chain', () => { var b = new ArrayBuffer(8, { maxByteLength: 1 << 10 }); for (var i = 0; i < 12; i++) b = b.transferToFixedLength(1 << 8); return [b.byteLength, b.resizable]; });
show('resizable dead small', () => { var n = 0; for (var i = 0; i < 12; i++) n += new ArrayBuffer(1, { maxByteLength: 1 << 10 }).byteLength; return n; });
show('slice small loop', () => { var b = new ArrayBuffer(1 << 8), n = 0; for (var i = 0; i < 12; i++) n += b.slice(0).byteLength; return n; });
show('typed copy small loop', () => { var a = new Uint8Array(1 << 8); for (var i = 0; i < 12; i++) a = new Uint8Array(a); return a.length; });
show('typed slice small loop', () => { var a = new Uint8Array(1 << 8); for (var i = 0; i < 12; i++) a = a.slice(); return a.length; });
show('toSorted small loop', () => { var a = new Uint8Array(1 << 8), n = 0; for (var i = 0; i < 12; i++) n += a.toSorted().length; return n; });
show('toReversed loop', () => { var a = new Uint8Array(1 << 8), n = 0; for (var i = 0; i < 12; i++) n += a.toReversed().length; return n; });
show('with loop', () => { var a = new Uint8Array(1 << 8), n = 0; for (var i = 0; i < 12; i++) n += a.with(0, 1).length; return n; });
show('buffer from view dead', () => { var n = 0; for (var i = 0; i < 12; i++) { var a = new Uint8Array(1 << 8); n += a.buffer.byteLength; } return n; });
show('detach by transfer holder views', () => { var n = 0; for (var i = 0; i < 12; i++) { var b = new ArrayBuffer(1 << 8), v = new Uint8Array(b); b.transfer(); n += v.length; } return n; });
show('fill dead', () => { var n = 0; for (var i = 0; i < 12; i++) n += new Float64Array(1 << 8).fill(1).length; return n; });
show('live eight', () => { var keep = []; for (var i = 0; i < 6; i++) keep.push(new ArrayBuffer(1 << 8)); return keep.length; });
show('grow near limit', () => { var keep = []; for (var i = 0; i < 6; i++) keep.push(new ArrayBuffer(1 << 8)); var b = new ArrayBuffer(1 << 8, { maxByteLength: 1 << 10 }); b.resize(1 << 10); return b.byteLength; });
show('sab small loop', () => { var n = 0; for (var i = 0; i < 12; i++) n += new SharedArrayBuffer(1 << 8).byteLength; return n; });
show('sab growable loop', () => { var n = 0; for (var i = 0; i < 12; i++) { var s = new SharedArrayBuffer(1, { maxByteLength: 1 << 10 }); s.grow(1 << 9); n += s.byteLength; } return n; });
show('sort comparator big', () => { var a = new Uint8Array(1 << 6).map((_, i) => i * 7), n = 0; for (var i = 0; i < 8; i++) n += a.sort((x, y) => y - x).length; return n; });
