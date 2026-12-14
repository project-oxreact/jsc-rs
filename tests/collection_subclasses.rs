// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let M=Map;Object.defineProperty(globalThis,'Map',{get(){print('get');return M}});
         print(new Map([[1,2]]).size,Map===M);delete globalThis.Map;print(typeof Map);
         try{new Map()}catch(e){print(e.name)}globalThis.Map=M;print(Map===M);
         print(new Map().getOrInsertComputed?.(...[1,()=>2]),Map.groupBy.name,Map.groupBy.length);
         let g=createGlobalObject(),F=g.Map;let m=new F();try{F()}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}
         try{new F([1])}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}
         g.Map=17;print(m instanceof F,new F().constructor===F)",
        "get\nget\n1 true\nundefined\nReferenceError\ntrue\n2 groupBy 2\ntrue false\ntrue false\ntrue true",
    ),
    (
        "function make(n){let M=Map;class B extends M{set(k,v){fullGC();return super.set(k,()=>v+n)}}return new B([[{},2]])}
         let b=make(7);gc();let k=b.keys().next().value;print(b.get(k)(),b instanceof Map);
         let S=Set;function* gen(){yield {a:1};fullGC();yield {a:2}}let s=new S(gen());gc();print([...s].map(x=>x.a).join());
         let g=createGlobalObject(),F=g.eval('(function F(){})');F.prototype=null;
         let p=new Proxy(F,{get(t,k){print(k);gc();return t[k]}});let t=Reflect.construct(Set,[[4,4]],p);
         print(t instanceof Set,t instanceof g.Set,t.size)",
        "9 true\n1,2\nprototype\nfalse true 1",
    ),
    (
        "let g=createGlobalObject();let M=new Proxy(g.Map,{get construct(){print('lookup');gc();return undefined},get(t,k){print(k);return t[k]}});
         let m=new M([[2,3]]);print(m instanceof g.Map,m instanceof Map,m.get(2));
         let S=new Proxy(Set,{construct(t,a,n){print('trap',n===S);return Reflect.construct(t,a,n)}});
         let s=new S([1,1,2]);print(s instanceof S,s instanceof Set,s.size);
         let A=new Proxy(Map,{});print(new A([[3,4]]).get(3));try{A()}catch(e){print(e.name)}
         let r=Proxy.revocable(Set,{});r.revoke();try{new r.proxy([3])}catch(e){print(e.name)}",
        "lookup\nprototype\ntrue false 3\ntrap true\ntrue true 2\n4\nTypeError\nTypeError",
    ),
    (
        "let M=Map,S=Set,entry=new Proxy([7,8],{get(t,k){print('entry',k);return t[k]}});
         let src=new Proxy({[Symbol.iterator](){print('open');return [entry].values()}},{get(t,k){print(k===Symbol.iterator);return t[k]}});
         class B extends M{}B.prototype.set=new Proxy(M.prototype.set,{apply(t,r,a){print(r instanceof B,a.join());return t.call(r,a[0],a[1])}});
         print(new B(src).get(7));S.prototype.add=new Proxy(S.prototype.add,{});print(new S([4,4]).size);
         let p=new Proxy(new M(),{});print(p instanceof Map);
         try{p.get(1)}catch(e){print(e.name)}try{print(p.size)}catch(e){print(e.name)}",
        "true\nopen\nentry 0\nentry 1\ntrue 7,8\n8\n1\ntrue\nTypeError\nTypeError",
    ),
    (
        "let n=0,it={ [Symbol.iterator](){return this}, next(){if(++n>1)return {done:true};return {value:new Proxy({},{get(t,k){print('entry',k);if(k==='1')throw 'value';return 9}}),done:false}}, return(){print('close');throw 'ignored'}};
         let M=Map;try{new M(it)}catch(e){print(e)}
         it.next=()=>{throw 'next'};try{new M(it)}catch(e){print(e)}
         it.next=()=>({value:1,done:++n>2});try{new M(it)}catch(e){print(e.name)}",
        "entry 0\nentry 1\nclose\nvalue\nnext\nclose\nTypeError",
    ),
    (
        "class M extends Map{}class S extends Set{}
         for(let C of [Map,Set]){
           let p=C.prototype,d=Object.getOwnPropertyDescriptor(C,'prototype'),c=Object.getOwnPropertyDescriptor(p,'constructor');
           let a=Object.getOwnPropertyDescriptor(C,Symbol.species),size=Object.getOwnPropertyDescriptor(p,'size').get;
           print(Object.getOwnPropertyNames(C).join(),Object.getOwnPropertyNames(p).join());
           print(d.writable,d.enumerable,d.configurable,c.writable,c.enumerable,c.configurable,p.constructor===C);
           print(C[Symbol.species]===C,a.get.call(S)===S,a.get.name,a.get.length,a.set,a.enumerable,a.configurable);
           print(size.name,size.length,size.call(new C()),size instanceof Function,p.has instanceof Function,p.has.length,p.has.name);
         }
         print(M[Symbol.species]===M,S[Symbol.species]===S,Map.prototype[Symbol.iterator]===M.prototype.entries,Set.prototype.keys===S.prototype.values)",
        "length,name,prototype,groupBy clear,delete,entries,forEach,get,has,keys,set,getOrInsert,getOrInsertComputed,size,values,constructor\nfalse false false true false true true\ntrue true get [Symbol.species] 0 undefined false true\nget size 0 0 true true 1 has\nlength,name,prototype add,clear,delete,entries,forEach,has,keys,size,values,union,intersection,difference,symmetricDifference,isSubsetOf,isSupersetOf,isDisjointFrom,constructor\nfalse false false true false true true\ntrue true get [Symbol.species] 0 undefined false true\nget size 0 0 true true 1 has\ntrue true true true",
    ),
    (
        "class M extends Map{static get [Symbol.species](){throw 'species'}}
         class S extends Set{static get [Symbol.species](){throw 'species'}}
         let grouped=M.groupBy([3,2,1],x=>x%2);let union=new S([1,2]).union(new S([2,3]));
         print(grouped instanceof M,grouped instanceof Map,grouped.get(1).join(),union instanceof S,union instanceof Set,[...union].join());
         let f=Map.groupBy;Map.groupBy=x=>x;print(Map.groupBy(5),f('aba',x=>x).size);
         let get=M.prototype.getOrInsertComputed,each=M.prototype.forEach,m=new M();
         print(get.call(m,3,x=>x+2));each.call(m,function(v,k,o){print(v,k,o===m,this.n)},{n:7});
         let g=createGlobalObject();print(g.Map.groupBy([1],x=>x) instanceof g.Map,g.Set.prototype.union.call(union,new Set()) instanceof g.Set)",
        "false true 3,1 false true 1,2,3\n5 2\n5\n5 3 true 7\ntrue true",
    ),
    (
        "for(let C of [Map,Set]){
           let p=C.prototype,wrong=C===Map?new Set():new Map();
           for(let f of [p.has,p.forEach,Object.getOwnPropertyDescriptor(p,'size').get])try{f.call(wrong,()=>{})}catch(e){print(e.name,e.message)}
           try{p.clear.call(Object.create(p))}catch(e){print(e.name)}
         }
         let m=new Map();delete Map.prototype.set;try{m.set(1,2)}catch(e){print(e.name)}
         try{new Map([[1,2]])}catch(e){print(e.name)}print(new Map().size)",
        "TypeError Map operation called on non-Map object\nTypeError Map operation called on non-Map object\nTypeError Map operation called on non-Map object\nTypeError\nTypeError Set operation called on non-Set object\nTypeError Set operation called on non-Set object\nTypeError Set operation called on non-Set object\nTypeError\nTypeError\nTypeError\n0",
    ),
    (
        "class M extends Map{tag=3;set(k,v){print(this.tag);gc();return super.set(k,v+1)}}
         class Sub extends M{}let m=new Sub([[1,2],[1,5]]);
         print(m.get(1),m.size,m.tag,m instanceof Sub,m instanceof M,m instanceof Map,Object.getPrototypeOf(M)===Map);
         class S extends Set{constructor(xs){super(xs);this.target=new.target}add(x){return super.add(x*2)}}
         class T extends S{}let t=new T([2,1,2]);print(t.target===T,t instanceof Set,[...t].join())",
        "undefined\nundefined\n6 1 3 true true true true\ntrue true 4,2",
    ),
    (
        "function F(){}F.prototype=Object.create(Map.prototype);
         let m=Reflect.construct(Map,[[[1,2]]],F);
         print(m instanceof F,m instanceof Map,m.get(1));
         let s=Reflect.construct(Set,[],F);print(s instanceof Map,s instanceof Set,Set.prototype.has.call(s,1));
         try{Reflect.construct(Set,[[1]],F)}catch(e){print(e.name)}
         let g=createGlobalObject();let G=g.eval('(function G(){})');G.prototype=3;
         let a=Reflect.construct(Map,[[[7,8]]],G);print(a instanceof g.Map,a instanceof Map,a.get(7));
         class B extends g.Set{}let b=new B([1,2]);gc();print(b instanceof B,b instanceof Set,b instanceof g.Set,b.size)",
        "true true 2\ntrue false false\nTypeError\ntrue false 8\ntrue false true 2",
    ),
    (
        "function F(){}F.prototype=Object.create(Set.prototype);
         let T=new Proxy(F,{get(t,k){print(k);gc();return t[k]}});
         let xs={get [Symbol.iterator](){print('iterator');return function(){return [1,2].values()}}};
         let s=Reflect.construct(Set,{length:1,get 0(){print('arg');return xs}},T);
         print(s instanceof F,s.size);
         try{Reflect.construct(Set,[xs],new Proxy(F,{get(){throw 'before'}}))}catch(e){print(e)}",
        "arg\nprototype\niterator\ntrue 2\nbefore",
    ),
    (
        "function* xs(){try{yield [1,2];yield [2,4];yield [3,6]}finally{print('close')}}
         class M extends Map{get set(){print('getter');return function(k,v){print(k,v);Object.defineProperty(this,'set',{value:null});if(k===2)throw 'stop'}}}
         class S extends Set{add(v){print(v[0]);throw 'stop'}}
         for(let C of [M,S])try{new C(xs())}catch(e){print(e.name||e)}",
        "getter\n1 2\n2 4\nclose\nstop\n1\nclose\nstop",
    ),
    (
        "let M=Map,S=Set;let m=new M([[5,6]]),s=new S([2,2]);gc();
         print(M===globalThis.Map,S===globalThis.Set,M===m.constructor,S===s.constructor,M===Map,S===Set);
         print(m.get(5),s.size,m instanceof Map,s instanceof Set,M instanceof Function,S instanceof Function);
         print(new M(...[[[3,4]]]).get(3),new Set(...[[1,1,2]]).size,new S('aba').size);
         for(let C of [M,S])try{C([])}catch(e){print(e.name,e.message)}",
        "true true true true true true\n6 1 true true true true\n4 2 2\nTypeError calling Map constructor without new is invalid\nTypeError calling Set constructor without new is invalid",
    ),
    (
        "function* pairs(){yield [2,'a'];yield [1,'b'];yield [2,'c']}
         let M=Map,S=Set;let m=new M(pairs()),s=new S(m.keys());fullGC();
         print([...m.keys()].join(),[...m.values()].join(),[...s].join(),new M(m).get(2));
         let a=new S([NaN,NaN,0,-0]);print(a.size,a.has(NaN),a.has(0))",
        "2,1 c,b 2,1 c\n2 true true",
    ),
    (
        "let M=Map,S=Set;Map=class R{};globalThis.Set=function(){};gc();
         let m=new M([[1,3]]),s=new S([7]);print(m instanceof M,m instanceof Map,s instanceof S,s instanceof Set);
         print(Map===globalThis.Map,Set===globalThis.Set,M.prototype===Object.getPrototypeOf(m));
         Map=M;Set=S;let r=new Map((Map=class X{},[[3,4]]));print(r instanceof M,r.get(3),new Set(s).has(7))",
        "true false true false\ntrue true true\ntrue 4 true",
    ),
    (
        "let g=createGlobalObject();let M=g.Map,S=g.Set;let m=new M([[1,2]]),s=new S([3,3]);gc();
         print(m.get(1),s.size,m instanceof M,m instanceof Map,s instanceof Set,s instanceof S);
         print(M!==Map,S!==Set,Object.getPrototypeOf(m)===g.Map.prototype,m.constructor===M,M instanceof g.Function);
         print(new Map(m).get(1),new Set(s).has(3))",
        "2 1 true false false true\ntrue true true true true\n2 true",
    ),
    (
        "let M=Map,S=Set;let seen;Object.defineProperty(S.prototype,'add',{get(){print('adder');seen=this;return function(x){gc();print('value',x,this===seen)}}});
         let xs={get [Symbol.iterator](){print('iterator');return function(){return [3,4].values()}}};
         print(new S(xs)===seen,new S(null).size);M.prototype.set=null;try{new M(xs)}catch(e){print(e.name,e.message)}",
        "adder\niterator\nvalue 3 true\nvalue 4 true\ntrue 0\nTypeError 'set' property of a Map should be callable.",
    ),
];

fn script(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{lines:?} {e:?}"));
    lines.join("\n")
}

#[test]
fn collection_subclasses() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn proxy_superclass_requires_prototype_support() {
    assert!(matches!(
        script("let P=new Proxy(Map,{});class D extends P{}").execute_value(1_000),
        Err(jsc_rs::interpreter::Error::Unsupported { .. })
    ));
}

#[test]
fn collection_keeps_a_proxy_prototype() {
    // The native shell prints `true` and `add` succeeds.
    assert_eq!(
        output(
            "function F(){}let p=new Proxy(Set.prototype,{});F.prototype=p;\
             let s=Reflect.construct(Set,[],F);print(Object.getPrototypeOf(s)===p);s.add(1)"
        ),
        "true"
    );
}

#[test]
fn collection_frames_share_limits() {
    use jsc_rs::interpreter::Error;
    for source in [
        "class S extends Set{add(x){return new S([x])}} try{new S([1])}catch(e){e.name}",
        "let M=new Proxy(Map,{});class R extends Map{set(k,v){return Reflect.construct(M,[[[k,v]]],R)}} try{new R([[1,2]])}catch(e){e.name}",
    ] {
        let recursive = script(source);
        assert!(matches!(
            recursive.execute_value(180),
            Err(Error::BudgetExceeded(_))
        ));
        assert_eq!(
            recursive.execute_value(200_000).unwrap().to_string(),
            "RangeError"
        );
    }
    let iterable =
        script("let S=Set;function* src(){for(let i=0;i<16;++i)yield i} new S(src()).size");
    assert!(matches!(
        iterable.execute_value(200),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(iterable.execute_value(10_000).unwrap().to_string(), "16");
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_collections() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let result = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{source}\n{result:?}"
        );
        assert_eq!(
            output(source),
            String::from_utf8(result.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
