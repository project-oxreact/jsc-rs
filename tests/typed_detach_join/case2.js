class A extends Uint8Array{join(s){return 'J'+s}}
class B extends Uint8Array{toString(){return 'B!'}}
const T=Object.getPrototypeOf(Uint8Array.prototype);
print(String(new A(2)),`${new A(2)}`,new A(2)+'',String(new B(2)),new B(2).join());
const buf=new ArrayBuffer(4),x=new A(buf);buf.transfer();
try{String(x)}catch(e){print(e.name)}
const buf2=new ArrayBuffer(4),y=new B(buf2);buf2.transfer();
print(String(y));try{y.join()}catch(e){print(e.name)}
const o=new Uint8Array(2);o.join=function(){return 'own'};print(String(o),o.toString());
print(T.toString.call({join(){return 'gj'}}),T.toString.call({}),T.toString.call(1),T.toString.call({join:1}),T.toString.call([1,2]));
try{T.toString.call(null)}catch(e){print(e.name)}
