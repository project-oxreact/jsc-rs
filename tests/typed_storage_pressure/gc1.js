function show(l, f) { try { var r = f(); print(l, '=>', typeof r === 'string' ? r : JSON.stringify(r)); } catch (e) { print(l, '!!', e.name + ': ' + e.message); } }
show('many dead buffers', () => { var n = 0; for (var i = 0; i < 12; i++) { n += new ArrayBuffer(1 << 8).byteLength; } return n; });
show('many dead views', () => { var n = 0; for (var i = 0; i < 12; i++) { n += new Uint8Array(1 << 8).length; } return n; });
show('dead resizable', () => { var n = 0; for (var i = 0; i < 12; i++) { n += new ArrayBuffer(1, { maxByteLength: 1 << 10 }).byteLength; } return n; });
show('transfer chain', () => { var b = new ArrayBuffer(1 << 8); for (var i = 0; i < 12; i++) b = b.transfer(); return b.byteLength; });
show('transfer grow chain', () => { var b = new ArrayBuffer(1 << 8); for (var i = 0; i < 12; i++) b = b.transfer((1 << 8) + i); return b.byteLength; });
show('slice chain', () => { var b = new ArrayBuffer(1 << 8), n = 0; for (var i = 0; i < 12; i++) n += b.slice(0).byteLength; return n; });
show('typed copies', () => { var a = new Uint8Array(1 << 8), n = 0; for (var i = 0; i < 12; i++) n += new Uint8Array(a).length; return n; });
show('subarray many', () => { var a = new Uint8Array(1 << 8), n = 0; for (var i = 0; i < 12; i++) n += a.subarray(i).length; return n; });
show('views of one buffer', () => { var b = new ArrayBuffer(1 << 8), n = 0; for (var i = 0; i < 12; i++) n += new Uint8Array(b, i).length; return n; });
show('retained then dropped', () => { var keep = []; for (var i = 0; i < 6; i++) keep.push(new ArrayBuffer(1 << 8)); keep = null; var n = 0; for (var i = 0; i < 6; i++) n += new ArrayBuffer(1 << 8).byteLength; return n; });
show('detached then dropped', () => { var n = 0; for (var i = 0; i < 12; i++) { var b = new ArrayBuffer(1 << 8); b.transfer(); n++; } return n; });
show('dv many', () => { var b = new ArrayBuffer(16), n = 0; for (var i = 0; i < 12; i++) n += new DataView(b, 1).byteLength; return n; });
show('view keeps buffer', () => { var a = (function () { return new Uint8Array(new ArrayBuffer(1 << 8)); })(); for (var i = 0; i < 12; i++) new ArrayBuffer(1 << 8); return a.buffer.byteLength; });
show('sab many', () => { var n = 0; for (var i = 0; i < 12; i++) n += new SharedArrayBuffer(1 << 8).byteLength; return n; });
show('from array many', () => { var n = 0, src = new Array(1 << 6).fill(1); for (var i = 0; i < 12; i++) n += new Float64Array(src).length; return n; });
