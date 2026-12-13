const b=new ArrayBuffer(4,{maxByteLength:8}),a=new Uint8Array(b,0,4),l=new Uint8Array(b,2),z=new Uint8Array(b,4,0);
print(a,l,z);
b.resize(3);
for(const v of [a,l,z]){try{print(v)}catch(e){print(e.name,e.message)}}
for(const v of [a,l]){try{String(v)}catch(e){print('S',e.name)}try{v+''}catch(e){print('+',e.name)}try{`${v}`}catch(e){print('T',e.name)}}
b.resize(5);print(String(a),l+'',z.length,String(z),l.length);b.resize(1);print(z.length);try{print(z)}catch(e){print(e.name)}
b.transfer();
for(const v of [a,l,z]){try{print(v.toString())}catch(e){print(e.name)}try{print(v.join('-'))}catch(e){print(e.name)}try{print(v.toLocaleString())}catch(e){print(e.name)}}
