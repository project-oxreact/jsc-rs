// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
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
