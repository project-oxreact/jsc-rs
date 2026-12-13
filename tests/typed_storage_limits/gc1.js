function show(l, f) { try { var r = f(); print(l, '=>', typeof r === 'string' ? r : JSON.stringify(r)); } catch (e) { print(l, '!!', e.name + ': ' + e.message); } }
show('many dead buffers', () => { var n = 0; for (var i = 0; i < 100; i++) { n += new ArrayBuffer(1 << 20).byteLength; } return n; });
show('many dead views', () => { var n = 0; for (var i = 0; i < 100; i++) { n += new Uint8Array(1 << 20).length; } return n; });
show('dead resizable', () => { var n = 0; for (var i = 0; i < 60; i++) { n += new ArrayBuffer(1, { maxByteLength: 1 << 22 }).byteLength; } return n; });
show('transfer chain', () => { var b = new ArrayBuffer(1 << 20); for (var i = 0; i < 100; i++) b = b.transfer(); return b.byteLength; });
show('transfer grow chain', () => { var b = new ArrayBuffer(1 << 18); for (var i = 0; i < 60; i++) b = b.transfer((1 << 18) + i); return b.byteLength; });
show('slice chain', () => { var b = new ArrayBuffer(1 << 20), n = 0; for (var i = 0; i < 100; i++) n += b.slice(0).byteLength; return n; });
show('typed copies', () => { var a = new Uint8Array(1 << 20), n = 0; for (var i = 0; i < 100; i++) n += new Uint8Array(a).length; return n; });
show('subarray many', () => { var a = new Uint8Array(1 << 20), n = 0; for (var i = 0; i < 2000; i++) n += a.subarray(i).length; return n; });
show('views of one buffer', () => { var b = new ArrayBuffer(1 << 20), n = 0; for (var i = 0; i < 2000; i++) n += new Uint8Array(b, i).length; return n; });
show('retained then dropped', () => { var keep = []; for (var i = 0; i < 6; i++) keep.push(new ArrayBuffer(1 << 24)); keep = null; var n = 0; for (var i = 0; i < 6; i++) n += new ArrayBuffer(1 << 24).byteLength; return n; });
show('detached then dropped', () => { var n = 0; for (var i = 0; i < 20; i++) { var b = new ArrayBuffer(1 << 24); b.transfer(); n++; } return n; });
show('dv many', () => { var b = new ArrayBuffer(16), n = 0; for (var i = 0; i < 2000; i++) n += new DataView(b, 1).byteLength; return n; });
show('view keeps buffer', () => { var a = (function () { return new Uint8Array(new ArrayBuffer(1 << 22)); })(); for (var i = 0; i < 60; i++) new ArrayBuffer(1 << 22); return a.buffer.byteLength; });
show('sab many', () => { var n = 0; for (var i = 0; i < 60; i++) n += new SharedArrayBuffer(1 << 20).byteLength; return n; });
show('from array many', () => { var n = 0, src = new Array(1 << 12).fill(1); for (var i = 0; i < 50; i++) n += new Float64Array(src).length; return n; });
