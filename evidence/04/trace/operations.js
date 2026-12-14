// SPDX-License-Identifier: BSD-3-Clause
// Exercise varargs, iterator and instanceof checkpoints and abrupt paths.
class Base { constructor(a,b){ this.total = a+b } }
class Child extends Base { constructor(...args){ super(...args) } }
function sum(a,b){ return a+b }
let args=[19,23], obj=new Child(...args);
print("spread",sum(...args),obj.total,obj instanceof Base,1 instanceof Base);
let log=[];
let custom={ [Symbol.hasInstance](v){log.push("hook");return v===obj} };
print("hook",obj instanceof custom,log.join(","));
try { print(obj instanceof 7) } catch(e){print("bad-rhs",e.name)}
function Bad(){}
Bad.prototype=7;
try { print(obj instanceof Bad) } catch(e){print("prototype",e.name)}
let list=[1,2,3];
Object.defineProperty(list,1,{ get(){log.push("read");return 4} });
let total=0;
for(const value of list) total+=value;
for(const char of "ab") log.push(char);
print("iterate",total,log.join(","));
let sequence={
    [Symbol.iterator](){log.push("iterator");return this},
    get next(){log.push("next");return function(){
        return {get done(){log.push("done");return false},get value(){log.push("value");throw 42}}
    }}
};
try { sum(...sequence) } catch(e){print("abrupt",e,log.join(","))}
class Private { #x=3; #f(){return this.#x} read(){return this.#f()} }
print("private",new Private().read());
let object={x:1,get y(){return this.x+1},set y(v){this.x=v}};
let key={toString(){log.push("key");return "y"}};
object[key]+=(log.push("rhs"),3);
print("property",object.x,log.join(","));
let flags=[];
for(let k in object) if(k in object) flags.push(k);
print("keys",flags.join(","),delete object.x);
let n=0;
for(let a=0;a<8;a++){
    n=((n+3)*a-(a**2))|0;
    n=(n^~a)+(n>>1)-(n>>>2)+(a<<2);
}
print("numeric",n,n%3,n/2,!n,typeof n,typeof obj,/a/.test("a"));
let reads=[];
let input={get length(){reads.push("length");return 1},get 0(){reads.push("index");return 42}};
for (let item of Array.prototype.values.call(input)) reads.push(item);
print("borrowed",reads.join(","));
