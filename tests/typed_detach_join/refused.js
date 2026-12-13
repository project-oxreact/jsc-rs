function t(l,f){try{print(l,'=>',JSON.stringify(f()));}catch(e){print(l,'!!',e.name+': '+e.message);}}
function det(C, n, off, len){ var b = new ArrayBuffer(16); var a = new C(b, off||0, len); b.transfer(); return a }
function oob(){ var b = new ArrayBuffer(8, { maxByteLength: 16 }); var a = new Uint8Array(b, 4, 4); b.resize(6); return a }
function oob2(){ var b = new ArrayBuffer(8, { maxByteLength: 16 }); var a = new Uint8Array(b, 4); b.resize(2); return a }
var log = [];
