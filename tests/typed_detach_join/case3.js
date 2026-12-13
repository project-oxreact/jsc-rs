let log=[];const b=new ArrayBuffer(4),a=new Uint8Array(b);
const sep={toString(){log.push('sep');b.transfer();return '-'}};
try{print(a.join(sep))}catch(e){print(e.name,log)}
const r=new ArrayBuffer(8,{maxByteLength:16}),v=new Uint8Array(r,0,8);
const s2={toString(){r.resize(2);return '.'}};
try{print(v.join(s2))}catch(e){print(e.name)}
const d=new ArrayBuffer(4),w=new Uint8Array(d);d.transfer();
for(const [n,f] of [['encodeURI',()=>encodeURI(w)],['encodeURIComponent',()=>encodeURIComponent(w)],['decodeURI',()=>decodeURI(w)],['decodeURIComponent',()=>decodeURIComponent(w)],['escape',()=>escape(w)],['unescape',()=>unescape(w)],['parseInt',()=>parseInt(w)],['parseFloat',()=>parseFloat(w)],['Number',()=>Number(w)],['String',()=>String(w)]]){try{f()}catch(e){print(n,e.name)}}
print(Object.prototype.toString.call(w),new Uint8Array([1,2,3]).toLocaleString());
