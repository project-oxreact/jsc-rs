function t(l,f){try{print(l,'=>',JSON.stringify(f()));}catch(e){print(l,'!!',e.name+': '+e.message);}}
var buffer = new ArrayBuffer(16);
var o = createGlobalObject();
var log = [];
function rb(n, m){ return new ArrayBuffer(n, { maxByteLength: m }) }
function det(){ var b = new ArrayBuffer(8); b.transfer(); return b }
class D extends DataView {}
