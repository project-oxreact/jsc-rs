function show(l, f) { try { var r = f(); print(l, '=>', typeof r === 'string' ? r : JSON.stringify(r)); } catch (e) { print(l, '!!', e.name + ': ' + e.message); } }
show('transfer chain 16m', () => { var b = new ArrayBuffer(1 << 24); for (var i = 0; i < 30; i++) b = b.transfer(); return b.byteLength; });
show('transfer chain resizable 16m', () => { var b = new ArrayBuffer(8, { maxByteLength: 1 << 24 }); for (var i = 0; i < 30; i++) b = b.transfer(i + 8); return [b.byteLength, b.maxByteLength]; });
show('transferToFixed chain', () => { var b = new ArrayBuffer(8, { maxByteLength: 1 << 24 }); for (var i = 0; i < 30; i++) b = b.transferToFixedLength(1 << 22); return [b.byteLength, b.resizable]; });
show('resizable dead 16m', () => { var n = 0; for (var i = 0; i < 40; i++) n += new ArrayBuffer(1, { maxByteLength: 1 << 24 }).byteLength; return n; });
show('slice 16m loop', () => { var b = new ArrayBuffer(1 << 24), n = 0; for (var i = 0; i < 30; i++) n += b.slice(0).byteLength; return n; });
show('typed copy 16m loop', () => { var a = new Uint8Array(1 << 24); for (var i = 0; i < 30; i++) a = new Uint8Array(a); return a.length; });
show('typed slice 8m loop', () => { var a = new Uint8Array(1 << 23); for (var i = 0; i < 30; i++) a = a.slice(); return a.length; });
show('toSorted 4m loop', () => { var a = new Uint8Array(1 << 22), n = 0; for (var i = 0; i < 20; i++) n += a.toSorted().length; return n; });
show('toReversed loop', () => { var a = new Uint8Array(1 << 22), n = 0; for (var i = 0; i < 20; i++) n += a.toReversed().length; return n; });
show('with loop', () => { var a = new Uint8Array(1 << 22), n = 0; for (var i = 0; i < 20; i++) n += a.with(0, 1).length; return n; });
show('buffer from view dead', () => { var n = 0; for (var i = 0; i < 20; i++) { var a = new Uint8Array(1 << 23); n += a.buffer.byteLength; } return n; });
show('detach by transfer holder views', () => { var n = 0; for (var i = 0; i < 20; i++) { var b = new ArrayBuffer(1 << 23), v = new Uint8Array(b); b.transfer(); n += v.length; } return n; });
show('fill huge dead', () => { var n = 0; for (var i = 0; i < 20; i++) n += new Float64Array(1 << 21).fill(1).length; return n; });
show('live eight', () => { var keep = []; for (var i = 0; i < 6; i++) keep.push(new ArrayBuffer(1 << 24)); return keep.length; });
show('grow near limit', () => { var keep = []; for (var i = 0; i < 6; i++) keep.push(new ArrayBuffer(1 << 24)); var b = new ArrayBuffer(1 << 20, { maxByteLength: 1 << 24 }); b.resize(1 << 24); return b.byteLength; });
show('sab 16m loop', () => { var n = 0; for (var i = 0; i < 20; i++) n += new SharedArrayBuffer(1 << 24).byteLength; return n; });
show('sab growable loop', () => { var n = 0; for (var i = 0; i < 20; i++) { var s = new SharedArrayBuffer(1, { maxByteLength: 1 << 24 }); s.grow(1 << 20); n += s.byteLength; } return n; });
show('sort comparator big', () => { var a = new Uint8Array(1 << 12).map((_, i) => i * 7), n = 0; for (var i = 0; i < 8; i++) n += a.sort((x, y) => y - x).length; return n; });
