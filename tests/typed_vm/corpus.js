// Programs for the typed array differential tests. Every line is independent and prints what the
// pinned native shell prints; tests/typed_vm.rs compares both shells with it and with its
// recorded output, corpus.golden.
try { var a = new Int8Array(5); print("Int8Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Int8Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Int8Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Int8Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Int8Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Int8Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Int8Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int8Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int8Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int8Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int8Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int8Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Int8Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int8Array(3); a[1] = 9; var c = new Int8Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array(5); print("Uint8Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Uint8Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Uint8Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Uint8Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Uint8Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Uint8Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Uint8Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8Array(3); a[1] = 9; var c = new Uint8Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(5); print("Uint8ClampedArray", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8ClampedArray(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8ClampedArray(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8ClampedArray(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8ClampedArray(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint8ClampedArray(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(3); a[1] = 9; var c = new Uint8ClampedArray(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Int16Array(5); print("Int16Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Int16Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Int16Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Int16Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Int16Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Int16Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Int16Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int16Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int16Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int16Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int16Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int16Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Int16Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int16Array(3); a[1] = 9; var c = new Int16Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Uint16Array(5); print("Uint16Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Uint16Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Uint16Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Uint16Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Uint16Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Uint16Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Uint16Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint16Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint16Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint16Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint16Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint16Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Uint16Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint16Array(3); a[1] = 9; var c = new Uint16Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Int32Array(5); print("Int32Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Int32Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Int32Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Int32Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Int32Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Int32Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Int32Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int32Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int32Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int32Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int32Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Int32Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Int32Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Int32Array(3); a[1] = 9; var c = new Int32Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Uint32Array(5); print("Uint32Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Uint32Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Uint32Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Uint32Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Uint32Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Uint32Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Uint32Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint32Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint32Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint32Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint32Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Uint32Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Uint32Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Uint32Array(3); a[1] = 9; var c = new Uint32Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Float16Array(5); print("Float16Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Float16Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Float16Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Float16Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Float16Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Float16Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Float16Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float16Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float16Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float16Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float16Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float16Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Float16Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float16Array(3); a[1] = 9; var c = new Float16Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Float32Array(5); print("Float32Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Float32Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Float32Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Float32Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Float32Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Float32Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Float32Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float32Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float32Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float32Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float32Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float32Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Float32Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float32Array(3); a[1] = 9; var c = new Float32Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { var a = new Float64Array(5); print("Float64Array", a.length, a.byteLength, a.byteOffset, a.BYTES_PER_ELEMENT, a) } catch (e) { print(e) }
try { var a = new Float64Array(4); a[0]=1.5; a[1]=-1.5; a[2]=300.7; a[3]=-129; print(a[0],a[1],a[2],a[3]) } catch (e) { print(e) }
try { var a = new Float64Array(8); a[0]=NaN; a[1]=Infinity; a[2]=-Infinity; a[3]=-0; a[4]=65535.5; a[5]=2147483648; a[6]=4294967297; a[7]=1e21; print(a[0],a[1],a[2],1/a[3],a[4],a[5],a[6],a[7]) } catch (e) { print(e) }
try { var a = new Float64Array(6); a[0]="12"; a[1]=true; a[2]=null; a[3]=undefined; a[4]=" 7 "; a[5]="0x10"; print(a[0],a[1],a[2],a[3],a[4],a[5]) } catch (e) { print(e) }
try { var a = new Float64Array([1,2,3.5,"4",null,undefined]); print(a.length, a) } catch (e) { print(e) }
try { var a = new Float64Array(new Float64Array([1.5, -2.5, 255.5, 70000, 1e10, NaN])); print(a) } catch (e) { print(e) }
try { var a = new Float64Array(new Int8Array([-1, 0, 127, -128])); print(a) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float64Array(b, 8); print(a.length, a.byteOffset, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float64Array(b, 0, 1); print(a.length, a.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float64Array(b, 3); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float64Array(b, 0, 100); print(a.length) } catch (e) { print(e) }
try { var b = new ArrayBuffer(16); var a = new Float64Array(b, 20); print(a.length) } catch (e) { print(e) }
try { var a = new Float64Array(); print(a.length, a.byteLength, a.buffer.byteLength) } catch (e) { print(e) }
try { var a = new Float64Array(3); a[1] = 9; var c = new Float64Array(a); c[1] = 7; print(a, c, a.buffer === c.buffer) } catch (e) { print(e) }
try { print(new Uint8Array(new Date(5)).length) } catch (e) { print(e) }
try { print(new Uint8Array(new Uint8Array(3).buffer).length) } catch (e) { print(e) }
try { print(new Uint8Array({length: "2", 0: "7"}) + "") } catch (e) { print(e) }
try { print(new Uint8Array({length: -1}).length) } catch (e) { print(e) }
try { print(new Uint8Array([1,,3]) + "") } catch (e) { print(e) }
try { print(new Float32Array([[1],[2,3],"",{}]) + "") } catch (e) { print(e) }
try { print(new Uint8Array(2**34+1)) } catch (e) { print(e) }
try { print(new ArrayBuffer(2**34+1)) } catch (e) { print(e) }
try { print(new ArrayBuffer(2**35)) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, {maxByteLength: 2**35})) } catch (e) { print(e) }
try { print(new ArrayBuffer(NaN).byteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer("5").byteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(-0.5).byteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(1.9).byteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(-1)) } catch (e) { print(e) }
try { print(new ArrayBuffer(2**53)) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, 5).byteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, {}).resizable) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, {maxByteLength: undefined}).resizable) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, {maxByteLength: 8}).resizable) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, {maxByteLength: 8}).maxByteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).maxByteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, {maxByteLength: 2}).maxByteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, {maxByteLength: -2}).maxByteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(4, {maxByteLength: "x"}).maxByteLength) } catch (e) { print(e) }
try { print(new ArrayBuffer(4).detached) } catch (e) { print(e) }
try { print(ArrayBuffer.isView(new Uint8Array(1))) } catch (e) { print(e) }
try { print(ArrayBuffer.isView(new ArrayBuffer(1))) } catch (e) { print(e) }
try { print(ArrayBuffer.isView([])) } catch (e) { print(e) }
try { print(ArrayBuffer.isView({})) } catch (e) { print(e) }
try { print(ArrayBuffer.isView()) } catch (e) { print(e) }
try { print(typeof new Uint8Array(1)) } catch (e) { print(e) }
try { print(typeof new ArrayBuffer(1)) } catch (e) { print(e) }
try { print(typeof Uint8Array) } catch (e) { print(e) }
try { print(typeof ArrayBuffer) } catch (e) { print(e) }
try { print(new Uint8Array(1) == new Uint8Array(1)) } catch (e) { print(e) }
try { print(new Uint8Array([5]) == 5) } catch (e) { print(e) }
try { print(new Uint8Array([5]) * 2) } catch (e) { print(e) }
try { print(new Uint8Array([5,6]) * 2) } catch (e) { print(e) }
try { print(new Uint8Array([]) * 2) } catch (e) { print(e) }
try { print(new Uint8Array([5]) + 1) } catch (e) { print(e) }
try { print(new Uint8Array([5,6]) + "x") } catch (e) { print(e) }
try { print("x" + new ArrayBuffer(1)) } catch (e) { print(e) }
try { print(new ArrayBuffer(1) == "[object ArrayBuffer]") } catch (e) { print(e) }
try { print(Number(new Uint8Array([7]))) } catch (e) { print(e) }
try { print(String(new Uint8Array([7,8]))) } catch (e) { print(e) }
try { print(parseInt(new Uint8Array([7,8]))) } catch (e) { print(e) }
try { print([new Uint8Array([1,2]), new Uint8Array([3])].join("|")) } catch (e) { print(e) }
try { print([1, new Uint8Array([3,4])].toString()) } catch (e) { print(e) }
try { var o = {}; o[new Uint8Array([1,2])] = 5; print(o["1,2"]) } catch (e) { print(e) }
try { var o = {"1,2": 5}; print(o[new Uint8Array([1,2])]) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2,3,4]); print(a[0], a[3], a[4], a[-1], a[1.5], a["1"], a["01"], a["-0"], a["1e0"], a[NaN], a[Infinity], a["Infinity"], a["NaN"], a[2**32], a[4294967295], a["x"], a[true], a[null]) } catch (e) { print(e) }
try { var a = new Uint8Array(4); a[0]=1; a[4]=9; a[-1]=9; a[1.5]=9; a["02"]=9; a["x"]=7; a["-0"]=9; a[NaN]=9; print(a, a.x, a["02"], a["-0"], a.length) } catch (e) { print(e) }
try { var a = new Uint8Array(4); a[2**32]=1; a[4294967295]=2; a[4294967294]=3; print(a, a[4294967294]) } catch (e) { print(e) }
try { var a = new Uint8Array(3); print(0 in a, 2 in a, 3 in a, -1 in a, "1" in a, "01" in a, "-0" in a, "x" in a, 1.5 in a, "length" in a, "byteLength" in a, "byteOffset" in a, "buffer" in a, "BYTES_PER_ELEMENT" in a, "fill" in a, "map" in a, "constructor" in a, "toString" in a, "push" in a, "foo" in a) } catch (e) { print(e) }
try { var a = new Uint8Array(3); a.foo = 5; print("foo" in a, a.foo, delete a.foo, "foo" in a, a.foo) } catch (e) { print(e) }
try { var a = new Uint8Array(3); print(delete a[1], delete a[5], delete a["x"], delete a.length, a.length, a[1]) } catch (e) { print(e) }
try { "use strict"; var a = new Uint8Array(3); print(delete a[5]); print(delete a[1]) } catch (e) { print(e) }
try { "use strict"; var a = new Uint8Array(3); a[10] = 1; a[-1] = 2; a[1.5] = 3; print(a, a[10]) } catch (e) { print(e) }
try { "use strict"; var a = new Uint8Array(3); a.length = 9 } catch (e) { print(e) }
try { "use strict"; var a = new Uint8Array(3); a.byteLength = 9 } catch (e) { print(e) }
try { "use strict"; var a = new Uint8Array(3); a.byteOffset = 9 } catch (e) { print(e) }
try { "use strict"; var a = new Uint8Array(3); a.buffer = 9 } catch (e) { print(e) }
try { "use strict"; var a = new Uint8Array(3); a.BYTES_PER_ELEMENT = 9 } catch (e) { print(e) }
try { var a = new Uint8Array(3); a.length = 9; a.byteLength = 1; a.buffer = 4; a.BYTES_PER_ELEMENT = 7; print(a.length, a.byteLength, a.BYTES_PER_ELEMENT, a.buffer.byteLength) } catch (e) { print(e) }
try { "use strict"; var b = new ArrayBuffer(3); b.byteLength = 9 } catch (e) { print(e) }
try { "use strict"; var b = new ArrayBuffer(3); b.resizable = 9 } catch (e) { print(e) }
try { "use strict"; var b = new ArrayBuffer(3); b.maxByteLength = 9 } catch (e) { print(e) }
try { "use strict"; var b = new ArrayBuffer(3); b.detached = 9 } catch (e) { print(e) }
try { var b = new ArrayBuffer(3); b.foo = 1; b.byteLength = 7; print(b.foo, b.byteLength, "foo" in b, "byteLength" in b, "slice" in b, "resize" in b) } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var x = new Uint8Array(b), y = new Uint16Array(b), z = new Float32Array(b, 4), w = new Uint8Array(b, 2, 3); y[0] = 0x0102; z[0] = 1; w[0] = 255; print(x, y, z, w, w.byteOffset, w.length, z.byteOffset, z.length, z.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var x = new Int8Array(b), y = new Uint8Array(b); x[0] = -1; x[1] = 200; print(y[0], y[1]); y[2] = 255; print(x[2]); } catch (e) { print(e) }
try { var b = new ArrayBuffer(8); var f = new Float64Array(b); f[0] = 1.5; var u = new Uint32Array(b); var l = u[0], h = u[1]; print(l, h); u[0] = 0; u[1] = 0x7ff80000; print(f[0]); u[1] = 0x7ff00000; print(f[0]); u[1] = 0xfff00000; print(f[0]); u[1] = 0x80000000; print(1/f[0]) } catch (e) { print(e) }
try { var f = new Float32Array(1); f[0] = 16777217; print(f[0]); f[0] = 1e40; print(f[0]); f[0] = -1e-50; print(1/f[0]); f[0]=0.1; print(f[0]) } catch (e) { print(e) }
try { var f = new Float16Array(1); f[0] = 65504; print(f[0]); f[0] = 65520; print(f[0]); f[0] = 1e-8; print(f[0]); f[0] = 0.1; print(f[0]); f[0]=-0; print(1/f[0]); f[0] = 6.1e-5; print(f[0]); f[0]=5.96e-8; print(f[0]) } catch (e) { print(e) }
try { var c = new Uint8ClampedArray(7); c[0] = 0.5; c[1] = 1.5; c[2] = 2.5; c[3] = 254.5; c[4] = 255.5; c[5] = NaN; c[6] = -Infinity; print(c) } catch (e) { print(e) }
try { var i = new Int32Array(3); i[0] = 2147483648; i[1] = -2147483649; i[2] = 4294967296 + 5; print(i); i[0] = 1e19; i[1] = -1e19; i[2] = 9007199254740993; print(i) } catch (e) { print(e) }
try { var i = new Uint32Array(3); i[0] = -1; i[1] = 4294967296; i[2] = 1.9; print(i) } catch (e) { print(e) }
try { var i = new Int8Array(3); i[0] = 128; i[1] = -129; i[2] = 255.9; print(i) } catch (e) { print(e) }
try { var a = new Uint8Array(3); a[0] = new Date(7); a[1] = [9]; a[2] = {}; print(a); a[0] = []; a[1] = [1,2]; a[2] = "  12  "; print(a) } catch (e) { print(e) }
try { var a = new Uint8Array(2); a[0] = new Uint8Array([6]); a[1] = new Uint8Array([6, 7]); print(a) } catch (e) { print(e) }
try { var a = new Uint8Array(1); var o = {}; a[0] = o; print(a) } catch (e) { print(e) }
try { var a = new Uint8Array(3); var i = 0; a[i++] = i; a[i++] = i; print(a, i) } catch (e) { print(e) }
try { var a = new Uint8Array(3); a[0] += 5; a[0]++; ++a[1]; a[2] -= 1; a[2] |= 3; print(a); print(a[0]++, a[0], --a[0], a[0]) } catch (e) { print(e) }
try { var a = new Float64Array(2); a[0] = 1.5; a[0] *= 2; a[1] = a[0] + 1; print(a, a[0] + a[1], a[0] < a[1], a[0] === 3, a[0] == "3") } catch (e) { print(e) }
try { var a = new Uint8Array([3,1,2]); var s = 0; for (var i = 0; i < a.length; i++) { s += a[i]; } print(s) } catch (e) { print(e) }
try { var a = new Uint8Array(100); for (var i = 0; i < a.length; i++) { a[i] = i * 3; } var s = 0; for (var i = 0; i < a.length; i++) { s += a[i]; } print(s, a[99], a[33]) } catch (e) { print(e) }
try { var a = new Uint8Array(3); var b = a; b[0] = 4; print(a[0], a === b, a == b, a !== new Uint8Array(3), a.buffer === b.buffer) } catch (e) { print(e) }
try { var a = new Uint8Array(3); print(a.buffer === a.buffer, a.buffer === new Uint8Array(3).buffer, a.buffer.byteLength) } catch (e) { print(e) }
try { var b = new ArrayBuffer(4); var a = new Uint8Array(b); a[1] = 7; var c = new Uint8Array(a.buffer); print(c[1], b === c.buffer) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 16}); var t = new Uint8Array(r); var f = new Uint8Array(r, 0, 4); var o = new Uint8Array(r, 2); var w = new Uint16Array(r); print(t.length, f.length, o.length, w.length); r.resize(8); print(t.length, f.length, o.length, w.length, r.byteLength); r.resize(2); print(t.length, f.length, o.length, w.length, f.byteLength, f.byteOffset); r.resize(3); print(t.length, f.length, o.length, w.length, o.byteOffset); r.resize(16); print(t.length, f.length, o.length, w.length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); var f = new Uint8Array(r, 2, 2); r.resize(3); f[0] = 9; print(f[0], f.length, 0 in f, f.byteLength); r.resize(4); print(f[0], f.length, 0 in f) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); var f = new Uint8Array(r, 2, 2); r.resize(3); print(new Uint8Array(f).length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); r.resize(9) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); r.resize(-1) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); r.resize() } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); r.resize("6"); print(r.byteLength, r.resize(1)) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4); r.resize(2) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); var a = new Uint8Array(r); a[3] = 5; r.resize(2); r.resize(4); print(a[3], a[0]) } catch (e) { print(e) }
try { var o = {}; o.resize(1) } catch (e) { print(e) }
try { var a = new Uint8Array(1); a.resize(1) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); var u = new Uint8Array(new ArrayBuffer(2)); print(new Uint32Array(r, 4).length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); print(new Uint32Array(r, 8).length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); print(new Uint32Array(r, 12).length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); print(new Uint8Array(r, 5).length) } catch (e) { print(e) }
try { var r = new ArrayBuffer(4, {maxByteLength: 8}); print(new Uint8Array(r, 0, 9).length) } catch (e) { print(e) }
try { var a = [new Uint8Array([1]), 2]; print(a.indexOf(a[0]), a.includes(a[0]), a.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2]); var o = {a: a}; print(o.a === a, o.a[1]) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2]); var arr = [a]; arr[0][1] = 9; print(a) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2]); print(a ? "t" : "f", !a, typeof a, a == null, a === undefined) } catch (e) { print(e) }
function fill(a, v) { for (var i = 0; i < a.length; i++) { a[i] = v + i; } return a; } var a = fill(new Int16Array(4), -2); print(a, fill(a, 100) === a, a[3])
function sum(a) { var s = 0; for (var i = 0; i < a.length; i++) { s += a[i]; } return s; } print(sum(new Float32Array([0.5, 0.25, 0.125])), sum(new Uint8Array(0)), sum(new Float64Array([1e300, 1e300])))
function make(n) { var b = new ArrayBuffer(n * 4); return new Int32Array(b); } var x = make(3), y = make(3); x[0] = 1; print(x, y, x.buffer === y.buffer)
try { print(Array.isArray(new Uint8Array(1))) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2]); var c = [].concat(a); print(c.length, c[0] === a) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2]); var c = [a, a]; print(c.length, c[0] === c[1], c.indexOf(a), c.lastIndexOf(a), c.includes(a)) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2]); var c = Array.of(a); print(c.length, c[0] === a); c.push(a); print(c.length) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2]); var o = {x: a, y: [a]}; o.x[0] = 9; o.y[0][1] = 8; print(a) } catch (e) { print(e) }
try { var a = new Uint8Array(3); a.p = 1; a.q = a; print(a.q === a, a.q.q.p, a) } catch (e) { print(e) }
try { var a = new Uint8Array(3); a[1] = 2; var b = new Uint8Array(a.buffer, 1); b[0] = 3; print(a, b, a.length - b.length) } catch (e) { print(e) }
try { var buf = new ArrayBuffer(12); var i8 = new Int8Array(buf), i16 = new Int16Array(buf, 2, 2), f32 = new Float32Array(buf, 8, 1); f32[0] = -2.5; i16[1] = -2; i8[2] = 1; print(i8, i16, f32, i8.length + i16.length + f32.length) } catch (e) { print(e) }
try { var u = new Uint32Array(2); u[0] = 0xdeadbeef; var b = new Uint8Array(u.buffer); print(b[0], b[1], b[2], b[3], b[4]) } catch (e) { print(e) }
try { var f = new Float64Array([3.141592653589793, -0, 1/3, 1e-320, 5e-324, 1.7976931348623157e308]); print(f, 1/f[1]) } catch (e) { print(e) }
try { var f = new Float32Array([3.141592653589793, 1/3, 3.4e38, 3.5e38, 1e-46, 1.4e-45]); print(f) } catch (e) { print(e) }
try { var f = new Float16Array([3.141592653589793, 1/3, 65504, 65519.9, 65520, 6e-8, 3e-8]); print(f) } catch (e) { print(e) }
try { var a = new Int32Array(new Float32Array([1.9, -1.9, 2147483648, NaN, Infinity])); print(a) } catch (e) { print(e) }
try { var a = new Float32Array(new Float64Array([1.1, 16777217, 1e39])); print(a) } catch (e) { print(e) }
try { var a = new Uint8ClampedArray(new Int16Array([-5, 300, 100])); print(a) } catch (e) { print(e) }
try { var a = new Uint8Array(new Uint8ClampedArray([200, 255])); a[0] += 100; print(a) } catch (e) { print(e) }
try { var a = new Int8Array(2); a[0] = 127; a[0]++; a[1] = -128; a[1]--; print(a) } catch (e) { print(e) }
try { var a = new Uint16Array(2); a[0] = 65535; ++a[0]; a[1] = 0; --a[1]; print(a) } catch (e) { print(e) }
try { var big = new Uint8Array(1 << 20); big[1048575] = 3; big[0] = 4; print(big.length, big.byteLength, big[1048575], big[0], big[1048576]) } catch (e) { print(e) }
try { var big = new Float64Array(1 << 17); print(big.byteLength, big.buffer.byteLength, big[131071]) } catch (e) { print(e) }
try { var s = ""; var a = new Uint8Array(3); a[0] = 65; for (var i = 0; i < 3; i++) { s += String.fromCharCode(a[i] + i); } print(s) } catch (e) { print(e) }
try { var a = new Uint8Array(2); print(a + "", `${a}`, a + a, a + 1, [a] + "", String([a, a])) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2]); print(a == "1,2", a == a, a != "1,2", "1,2" == a, a < "2", a > 1, a < 3) } catch (e) { print(e) }
try { var a = new Uint8Array(0); print(a + "", a == "", a == 0, a * 1, +a, -a, !a) } catch (e) { print(e) }
try { var a = new ArrayBuffer(2); print(a + "", a == "[object ArrayBuffer]", `${a}`, [a].join(), String(a), a * 1, +a) } catch (e) { print(e) }
try { var a = new Uint8Array([1,2,3]); print(Math.max(a[0], a[1], a[2]), Math.max(a), Math.min(new Uint8Array([4])), isNaN(a), isNaN(new Uint8Array(0)), parseFloat(a), Number(new Uint8Array([5]))) } catch (e) { print(e) }
try { var a = new Float32Array([1.5]); print(a[0].toFixed(2), a[0].toString(), (a[0] * 2).toString(2), typeof a[0], a[0] + "x") } catch (e) { print(e) }
try { var a = new Uint8Array(2); var k = "1"; a[k] = 5; var j = 0; a[j] = 6; var f = 1.0; a[f] = 7; print(a, a["0"], a[0.0], a[-0], a["-0"]) } catch (e) { print(e) }
try { var a = new Uint8Array(2); a[-0] = 9; print(a[0], a[-0], 0 in a, -0 in a) } catch (e) { print(e) }
try { var a = new Uint8Array(2); a[0.5 + 0.5] = 5; a[2 - 1.5] = 6; print(a) } catch (e) { print(e) }
try { var a = new Uint8Array(3); var o = {}; o[a] = 1; a[0] = 1; o[a] = 2; var k = ""; for (var p in o) { k += p + ";"; } print(k) } catch (e) { print(e) }
try { var objs = []; for (var i = 0; i < 300; i++) { var a = new Uint8Array(1024); a[i % 1024] = i; objs.push(a); } var t = 0; for (var i = 0; i < 300; i++) { t += objs[i][i % 1024]; } print(objs.length, t % 256, objs[299][299], objs[0][0], objs[1][0], objs[1][1]) } catch (e) { print(e) }
try { for (var i = 0; i < 400; i++) { var b = new ArrayBuffer(1 << 20); var a = new Uint8Array(b); a[5] = i; } print(a[5], b.byteLength) } catch (e) { print(e) }
try { var keep = new Uint8Array(8); keep[3] = 77; var kb = keep.buffer; for (var i = 0; i < 400; i++) { var t = new Float64Array(1 << 15); t[i] = i; var o = {n: i}; } print(keep[3], keep.buffer === kb, kb.byteLength, new Uint8Array(kb)[3]) } catch (e) { print(e) }
try { var holder = {}; holder.v = new Int16Array(4); holder.v[2] = -3; for (var i = 0; i < 300; i++) { var t = new Int16Array(4096); t[0] = i; } print(holder.v[2], holder.v.buffer.byteLength, holder.v.length) } catch (e) { print(e) }
try { var arr = [new Uint8Array(2), new Uint8Array(2)]; arr[1][1] = 5; for (var i = 0; i < 300; i++) { new Uint8Array(65536); } print(arr[1][1], arr[0][1], arr.length) } catch (e) { print(e) }
try { print(typeof new Float16Array(1)) } catch (e) { print(e) }
try { print(new Float16Array(2).BYTES_PER_ELEMENT) } catch (e) { print(e) }
try { print(new Float64Array(2).BYTES_PER_ELEMENT) } catch (e) { print(e) }
try { print(new Uint8ClampedArray(2).BYTES_PER_ELEMENT) } catch (e) { print(e) }
try { var e = 0; try { new Uint8Array(-5) } catch (x) { e = x.name + "|" + x.message; } print(e) } catch (e) { print(e) }
try { try { new Uint8Array(-5) } catch (x) { print(x.name, x.message, String(x), x + "") } } catch (e) { print(e) }
try { try { Float64Array(1) } catch (x) { print(x.name + ": " + x.message) } } catch (e) { print(e) }
try { try { new ArrayBuffer(1).resize(0) } catch (x) { print(x.name + ": " + x.message) } } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), 8).length) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), 9).length) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), 8, 1).length) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), "2", "3").length) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), undefined, undefined).length) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), null, null).length) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), NaN).length) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), 1.9, 2.9).byteOffset) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), 1.9, 2.9).length) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), 0, 2**53)) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(8), 2**53)) } catch (e) { print(e) }
try { print(new Float64Array(new ArrayBuffer(24), 8, 2).byteLength) } catch (e) { print(e) }
try { print(new Float64Array(new ArrayBuffer(24), 4)) } catch (e) { print(e) }
try { print(new Uint8Array(new ArrayBuffer(0)).length) } catch (e) { print(e) }
try { print(new Float64Array(new ArrayBuffer(0), 0).length) } catch (e) { print(e) }
try { print(new Uint8Array(new Uint8Array(0)).length) } catch (e) { print(e) }
try { print(new Uint8Array(new Uint8Array(new ArrayBuffer(16), 4, 4)).byteOffset) } catch (e) { print(e) }
try { print(new Uint8Array(new Uint8Array(new ArrayBuffer(16), 4, 4)).buffer.byteLength) } catch (e) { print(e) }
try { print(new Uint16Array(new Uint8Array([1,2,3,4])).length) } catch (e) { print(e) }
try { print(new Uint16Array(new Uint8Array([1,2,3,4]).buffer).length) } catch (e) { print(e) }
try { print(new Uint16Array(new Uint8Array([1,2,3,4]).buffer)[1]) } catch (e) { print(e) }
try { print(new Uint8Array([1,2,3,4]).buffer.byteLength) } catch (e) { print(e) }
try { print(new Uint8Array({}).buffer.byteLength) } catch (e) { print(e) }
try { print(new Uint8Array({length: 3, 1: 5}) + "") } catch (e) { print(e) }
try { print(new Uint8Array({length: 3.9}).length) } catch (e) { print(e) }
try { print(new Uint8Array({length: "2"}).length) } catch (e) { print(e) }
try { print(new Uint8Array({length: null}).length) } catch (e) { print(e) }
try { print(new Uint8Array({length: 0, 0: 5}).length) } catch (e) { print(e) }
try { print(new Uint8Array(new Date(0)).length) } catch (e) { print(e) }
try { print(new Uint8Array([[], [1], [1,2], "7", true, null, undefined, NaN, {}, new Date(9)]) + "") } catch (e) { print(e) }
