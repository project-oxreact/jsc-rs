let events=[];
function arg(){events.push("argument"); return {toString(){events.push("coerce");return "text"}}}
class S extends Symbol {}
class V extends Symbol {
  x = events.push("field");
  constructor(){events.push("before");try{super(arg())}finally{events.push("finally")}events.push("after")}
}
class T extends Symbol {constructor(){return {x:42}}}
class A extends Symbol {constructor(){try{super()}catch(e){return {x:e.name}}}}
class B extends Symbol {constructor(){super((()=>{throw "sentinel"})())}}
class C extends Symbol {constructor(){super(...[arg()])}}
function check(label,f) {
    events=[];
    try { let r=f();print(label,"ok",typeof r,r && r.x,events.join(",")); }
    catch(e){ print(label,"threw",e.name||e,e.line,e.column,events.join(","),e.message)}
}
print(Object.getPrototypeOf(S)===Symbol,Object.getPrototypeOf(S.prototype)===Symbol.prototype)
check("default",()=>new S());
check("explicit",()=>new V());
check("return",()=>new T());
check("catch",()=>new A());
check("abrupt",()=>new B());
check("spread",()=>new C());
check("construct",()=>new Symbol(arg()));
check("call",()=>Symbol(arg()));
check("reflect",()=>Reflect.construct(Symbol,[arg()]));
check("newTarget",()=>Reflect.construct(Object,[],Symbol));
check("heritage",()=>class Bad extends Symbol.for {});
check("ordinary",()=>class Good extends Object {});
