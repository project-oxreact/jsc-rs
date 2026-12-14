// SPDX-License-Identifier: BSD-3-Clause
function defaults(x) { return function(y=x) { return [+y,-y,y>=1,y<=1,y==1,y!=2,y&1].join(",") } }
function mapped(x) { arguments[0]--; x--; return arguments[0] }
function fixed(x) { "use strict"; arguments[0]=7; return [x,arguments[0]].join(",") }
print("values",defaults("1")(),mapped(5),fixed(42));
let n=0;
try { throw null } catch(e) {
    try { let {value}=e; } catch (err) {print("pattern",err.name)}
    try { let x=x; } catch (err) {print("tdz",err.name)}
}
class Parent {
    get n(){return this.value}
    set n(x){this.value=x}
}
class Derived extends Parent {
    #x;
    #method(){}
    check(v){return (#x in v) && (#method in v)}
    write(v){super.n=v;return super.n}
}
let obj=new Derived;
print("private",obj.check(obj),obj.check({}),obj.write(42));
function* g(){yield 1;yield* [2,3]}
for(let v of g()) n+=v;
print("generator",n);
function compare(a,b) {
    if (a==b) return 1;
    if (a<b) return 2;
    if (a>=b) return 3;
    if (a!=null) return 4;
    return 5
}
print("compare",compare(1,1),compare(2,3),compare(3,2),compare(4,NaN),compare(null,NaN));
