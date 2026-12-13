function show(l, f) { try { var r = f(); print(l, '=>', typeof r === 'string' ? r : JSON.stringify(r)); } catch (e) { print(l, '!!', e.name + ': ' + e.message); } }
var other = createGlobalObject();
show('other realm dead loop', () => { var n = 0; for (var i = 0; i < 30; i++) n += new other.ArrayBuffer(1 << 24).byteLength; return n; });
show('cross realm view of buffer loop', () => { var n = 0; for (var i = 0; i < 30; i++) n += new other.Uint8Array(new ArrayBuffer(1 << 24)).length; return n; });
show('cross realm transfer loop', () => { var b = new other.ArrayBuffer(1 << 24); for (var i = 0; i < 30; i++) b = ArrayBuffer.prototype.transfer.call(b); return b.byteLength; });
show('cross realm slice species loop', () => { var b = new ArrayBuffer(1 << 24), n = 0; b.constructor = { [Symbol.species]: other.ArrayBuffer }; for (var i = 0; i < 30; i++) n += b.slice(0).byteLength; return n; });
show('cross realm typed from', () => { var a = new other.Uint8Array(1 << 24), n = 0; for (var i = 0; i < 20; i++) n += Uint8Array.from(a).length; return n; });
