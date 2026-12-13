// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser;
use std::{env, path::PathBuf, process::Command};

const VALID: &[&str] = &[
    r"({\u0069f:a}=o)",
    r"({\u0065val}=o)",
    "[a,,(o.x), ...[b,...c]]=xs",
    "({a=1, [key()]: [o[i]]=xs, ...o.rest}=src)",
    "({__proto__:a,__proto__:b}=src)",
    "({x:((o).x)=1}=src)",
    "[...(x)]=xs",
    "[...{length:x}]=xs",
    "for ({x=1} of xs);for ([x] in obj);",
    "async function f(){for await ([o[await k()]] of xs);}",
    "function* g(){[o[yield]]=xs}",
    "({a=0}={})=>a",
    "({x: [a] = []});[...a,];({...o,});",
    "[a] = [b] = xs",
    "'use strict'; ({eval:o.eval,arguments:x}=src)",
];
const INVALID: &[&str] = &[
    r"({\u0069f}=o)",
    "([x])=xs",
    "({x})=src",
    "([([x])]=xs)",
    "[(x=1)]=xs",
    "({x:(y=1)}=src)",
    "({x=1})",
    "({a:{x=1}})",
    "({x=({y=2})}=src)",
    "({x=1}.x=src)",
    "({__proto__:a,__proto__:b})",
    "[x]+=xs",
    "++[x]",
    "({x}++)",
    "[x+=1]=xs",
    "[x?.y]=xs",
    "[f()]=xs",
    "[...a,]=xs",
    "[...a,,]=xs",
    "[...x=1]=xs",
    "({...x,}=src)",
    "({...x,y}=src)",
    "({...[x]}=src)",
    "({...{x}}=src)",
    "({m(){}}=src)",
    "({get x(){}}=src)",
    "for (([a]) of xs);",
    "for ([a]=xs of ys);",
    "for ({x=1};;);",
    "'use strict';[eval]=xs",
    "'use strict';({arguments=1}=o)",
    "'use strict';for ({a:[(eval)]} in o);",
    "'use strict';({...arguments}=x)",
];

#[test]
fn cover_grammar_and_early_errors() {
    for (inputs, valid) in [(VALID, true), (INVALID, false)] {
        for source in inputs {
            let result = parser::parse(&source.encode_utf16().collect::<Vec<_>>());
            assert_eq!(result.is_ok(), valid, "{source}: {:?}", result.err());
        }
    }
    for source in ["[eval]=xs", "({x=1})"] {
        assert!(parser::parse_module(&source.encode_utf16().collect::<Vec<_>>()).is_err());
    }
}

fn native(source: &str) -> String {
    let shell = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let result = Command::new(shell)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_syntax() {
    for (inputs, valid) in [(VALID, true), (INVALID, false)] {
        for source in inputs {
            let probe =
                format!("try{{checkScriptSyntax({source:?});print(true)}}catch(e){{print(false)}}");
            assert_eq!(native(&probe), valid.to_string(), "{source}");
        }
    }
}

fn script(source: &str) -> jsc_rs::compiler::Script {
    jsc_rs::compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|error| panic!("{source}\n{error:?}"))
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
        .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    lines.join("\n")
}

fn check(cases: &[(&str, &str)], live: bool) {
    for &(source, expected) in cases {
        if live {
            assert_eq!(native(source), expected, "{source}");
        }
        assert_eq!(output(source), expected, "{source}");
    }
}

const ASSIGN: &[(&str, &str)] = &[
    ("let x=[3,,[4],6,7],orig=x,a,b={},i=0;let result=([x,,[b[i++]=9],...a]=x);
      print(result===orig,x,i,b[0],a.join());let z;print(([z]=[b.y]=orig)===orig,z,b.y)",
      "true 3 1 4 6,7\ntrue 3 3"),
    ("let src={x:3,y:4},orig=src,obj={},z;print(({x:src,y:obj.p,z=5}=src)===orig,src,obj.p,z);
      let a,b;({p:[a,{q:b=9}={}]=[1]}={});print(a,b);[...(obj.list)]=[1,2];print(obj.list.join())",
      "true 3 4 5\n1 9\n1,2"),
    ("let dst={set x(v){print('set',v)}},key={toString(){print('convert');return 'x'}},src={get x(){print('get')}};
      function ref(){print('ref');return dst}function fallback(){print('default');return 5}
      ({[key]:ref()[key]=fallback()}=src);let it={[Symbol.iterator](){print('open');return this},next(){print('next');return {value:1}},return(){print('close');return {}}};[ref()[key]]=it",
      "convert\nref\nget\ndefault\nconvert\nset 5\nopen\nref\nnext\nconvert\nset 1\nclose"),
    ("let s=Symbol('key'),t=Symbol('kept'),o={},a,b,c;let src={get [s](){print('read');return 4},get tail(){print('tail');return 6},[t]:9,1:3};
      function rest(){print('rest');return o}
      ({[s]:a,1:b,...rest().r}=src);print(a,b,o.r[s],o.r[t],o.r[1],o.r.tail);
      ({__proto__:c,__proto__:b}=src);print(c===b,b===Object.prototype)",
      "read\nrest\ntail\n4 3 undefined 9 undefined 6\ntrue true"),
    ("let dst={},before=dst,key='a',a;let src={get x(){dst={};key='b';gc();return 17}};({x:dst[key]}=src);print(before.a,dst.a,dst.b);
      let xs=[];[a=(xs[1]=6),dst[key]=7,...dst.r]=xs;print(a,dst.b,dst.r.length)",
      "17 undefined undefined\n6 7 0"),
    ("let obj={},count=0;function ref(){print('ref',++count);return obj}let xs={[Symbol.iterator](){return this},next(){print('next');return {done:true}},return(){print('unexpected');return {}}};[ref().x,ref().y=4,...ref().z]=xs;print(obj.x,obj.y,obj.z.length)",
      "ref 1\nnext\nref 2\nref 3\nundefined 4 0"),
    ("let a,b;[a,...{length:b}]=[1,2,3];print(a,b);[a,...[b=4]]=[1];print(b);({a,b=3}='hi');print(a,b);
      let n=0;try{({[n++]:a}=null)}catch(e){print(e.name,n)}",
      "1 2\n4\nundefined 3\nTypeError 0"),
    ("let a;({a=()=>4}={});print(a(),a.name);let f=()=>{[a]=[7]};f();print(a);function test(x){[x]=[8];print(arguments[0])}test(2)",
      "4 a\n7\n8"),
];

const ABRUPT: &[(&str, &str)] = &[
    ("function f(){let x,o={},src={[Symbol.iterator](){return this},next(){return {get value(){throw 1}}},return(){print('close');return {}}};
      try{[x]=src}catch{print('local')}try{[o.x]=src}catch{print('member')}try{[,]=src}catch{print('elision')}try{[...o.x]=src}catch{print('rest')}
      let a=[0];Object.defineProperty(a,0,{get(){throw 'array'}});Object.getPrototypeOf([].values()).return=src.return;try{[o.x]=a}catch(e){print(e)}}f()",
      "local\nclose\nmember\nelision\nclose\nrest\narray"),
    ("function make(label){return {[Symbol.iterator](){print('open',label);return this},next(){print('next',label);return {}},return(){print('close',label);throw 'secondary'}}}
      function bad(){throw 'primary'}let o={};try{[o[([o[bad()]]=make('inner'),'key')]]=make('outer')}catch(e){print(e)}
      try{[o.x=bad()]=make('default')}catch(e){print(e)}",
      "open outer\nopen inner\nclose inner\nclose outer\nprimary\nopen default\nnext default\nclose default\nprimary"),
    ("function make(result){return {[Symbol.iterator](){return this},next(){return result},get return(){print('return');throw 'secondary'}}}
      let x;for(let r of [1,{get done(){throw 'done'}},{get value(){throw 'value'}}]){try{[x]=make(r)}catch(e){print(e.name||e)}}
      try{[x]=make({value:1})}catch(e){print(e,x)}
      let o={set x(v){throw 'setter'}};try{[o.x]=make({})}catch(e){print(e)}",
      "TypeError\ndone\nreturn\nvalue\nreturn\nsecondary 1\nreturn\nsetter"),
    ("let xs={[Symbol.iterator](){return this},next(){print('next');return {value:1}},return(){print('close');return {}}};
      try{[x]=xs;let x}catch(e){print(e.name)}const a=3;try{[a]=xs}catch(e){print(e.name,a)}
      try{({p:b}={get p(){print('get');return 2}});let b}catch(e){print(e.name)}",
      "next\nclose\nReferenceError\nnext\nclose\nTypeError 3\nget\nReferenceError"),
    ("let xs={[Symbol.iterator](){return this},next(){return {value:2}},return(){print('close');return 4}};let x;try{[]=xs}catch(e){print(e.name)}
      try{[x]=xs}catch(e){print(x,e.name)}let closed=false;try{[x]=[1]}finally{print('finally')}",
      "close\nTypeError\nclose\n2 TypeError\nfinally"),
];

#[test]
fn reference_order_and_result() {
    check(ASSIGN, false)
}
#[test]
fn close_and_abrupt_completion() {
    check(ABRUPT, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_assignment() {
    check(ASSIGN, true);
    check(ABRUPT, true)
}

const HEADS: &[(&str, &str)] = &[
    ("let x, obj={},i=0;for ([x,obj[i++]] of new Map([[1,2],[3,4]]))print(x,obj[i-1]);print(i,x);
      for ({[0]:x,...obj.rest} in {ab:1,cd:2})print(x,obj.rest[1]);
      for ([x]=[1];x<3;[x]=[x+1])print(x)",
      "1 2\n3 4\n2 3\na b\nc d\n1\n2"),
    ("let x,obj={}; for({x=4,y:[obj.x]} of [{y:[2]},{x:7,y:[8]}])print(x,obj.x);
      async function f(){for await ([obj[await 'p'],x] of [[3,4]]){print(obj.p,x);break}}f();drainMicrotasks()",
      "4 2\n7 8\n3 4"),
    ("function iterable(label,value){let n=0;return {[Symbol.iterator](){return this},next(){print('step',label);return {value,done:n++>0}},return(){print('close',label);throw label}}}
      let obj={set x(v){throw 'setter'}};try{for ([obj.x] of iterable('outer',iterable('inner',1))){print('bad')}}catch(e){print(e)}
      let x;try{for([x] of iterable('outside',iterable('inside',2))){print('bad')}}catch(e){print(e,x)}",
      "step outer\nstep inner\nclose inner\nclose outer\nsetter\nstep outside\nstep inside\nclose inside\nclose outside\ninside 2"),
    ("let x;let p=Iterator.prototype;print(p===Object.getPrototypeOf(Object.getPrototypeOf([].values())));
      p.return=function(){print('close');return {}};for([x] of [[1],[2]]){print(x);if(x===1)continue;break}
      function f(Iterator){return Iterator.prototype}print(f({prototype:7}))",
      "true\nclose\n1\nclose\n2\nclose\n7"),
];

#[test]
fn loop_head_references_and_nested_cleanup() {
    check(HEADS, false);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_heads() {
    check(HEADS, true);
}

// Keep every assertion and the live delete/reinsert and clear/reinsert
// loops. Bound both the shell repetition count and the number of steps
// in an individual traversal. Test 8 inserts key 20 first, so the new
// break point must still follow that key in numeric order.
fn bounded_collection_cases() -> [String; 2] {
    let root = PathBuf::from(env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    let read = |name| std::fs::read_to_string(root.join(name)).unwrap();
    let storage = read("destructuring-map-or-set-without-storage.js");
    let iteration = read("map-iteration.js");
    assert_eq!(storage.matches("testLoopCount").count(), 1);
    assert_eq!(iteration.matches("i === 1000").count(), 4);
    assert!(iteration.contains("key === 250") && iteration.contains("i === 251"));
    [
        storage.replace("testLoopCount", "2"),
        iteration
            .replace("i < 100;", "i < 2;")
            .replace("i === 1000", "i === 8")
            .replace("i < 500;", "i < 28;")
            .replace("key === 250", "key === 24")
            .replace("i === 251", "i === 25"),
    ]
}

#[test]
#[ignore = "requires pinned WEBKIT_SOURCE"]
fn pinned_collection_assignments() {
    for source in bounded_collection_cases() {
        assert_eq!(output(&source), "");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_SOURCE and WEBKIT_RELEASE"]
fn native_collection_assignments() {
    for source in bounded_collection_cases() {
        assert_eq!(native(&source), "");
        assert_eq!(output(&source), "");
    }
}

const SCOPE: &[(&str, &str)] = &[
    ("class B{set x(v){print('set',v)}}class C extends B{run(){let k={toString(){print('convert');return 'x'}};
      let it={[Symbol.iterator](){return this},next(){print('next');return {value:9}},return(){print('close');return {}}};
      [super[(print('expr'),k)]]=it;({v:super[k]}={get v(){print('get');return 3}})}}new C().run()",
      "expr\nnext\nconvert\nset 9\nclose\nget\nconvert\nset 3"),
    ("function outer(){let x=0;let held={id:13};held.self=held;return [()=>{[x]=[held]},()=>x]}let [set,get]=outer();gc();set();fullGC();print(get().self===get(),get().id)",
      "true 13"),
    ("function f(){function write(){[x]=[3]}try{write()}catch(e){print(e.name)}let x=1;write();print(x)}f();
      let a=0;try{[a,b]=[5,7];const b=0}catch(e){print(e.name,a)}",
      "ReferenceError\n3\nReferenceError 5"),
    ("function foo(){return 1}let old=foo;[foo]=[()=>3];print(old(),foo());
      const c=()=>4;try{({c}={c:5})}catch(e){print(e.name,c())}
      function f(){let a;eval('[a]=[8]');print(a)}f()",
      "1 3\nTypeError 4\n8"),
    ("[freshName]=[3];for ({v:otherName} of [{v:5}]){}print(freshName,globalThis.freshName,otherName);
      function f(){'use strict';try{[unknownName]=[1]}catch(e){print(e.name)}}f()",
      "3 3 5\nReferenceError"),
    ("function* g(o){let it={[Symbol.iterator](){return this},next(){return {value:7}},return(){fullGC();print('closed');return {}}};it.self=it;
      let result=([o[yield 1]]=it);print(result===it,o.x)}
      let a=g({});print(a.next().value);fullGC();a.next('x');let b=g({});b.next();gc();print(b.return(4).value)",
      "1\nclosed\ntrue 7\nclosed\n4"),
    ("class Base {set x(v){this.n=v}}class C extends Base {#p;run(){[super.x,this.#p]=[3,5];print(this.n,this.#p)}}
      new C().run();class D extends Base{constructor(out){super();let self=this;(async()=>{[this.a,this[await 'b']]=[await 6,await 7];fullGC();({c:this.c}=await {c:8});out.push(self===this,this.a,this.b,this.c)})()}}
      let out=[];new D(out);drainMicrotasks();print(out.join())",
      "3 5\ntrue,6,7,8"),
    ("let a,r,k='x',src={x:1,y:2,z:3};let p=new Proxy(src,{get(t,n){print('get',n);return t[n]},ownKeys(t){print('keys');return ['x','y','z']},getOwnPropertyDescriptor(t,n){print('desc',n);return Object.getOwnPropertyDescriptor(t,n)}});
      ({[k]:k,...r}=p);print(k,r.y,r.z,r.x)",
      "get x\nkeys\ndesc y\nget y\ndesc z\nget z\n1 2 3 undefined"),
];

#[test]
fn captures_tdz_and_suspended_targets() {
    check(SCOPE, false);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_scope() {
    check(SCOPE, true);
}

const BUDGET: &[&str] = &[
    "let n=0,o={};let src={[Symbol.iterator](){return this},next(){print(n);return {value:n++,done:n>11}}};[...o.items]=src;o.items.length",
    "let r,o=[0,1,2,3,4,5,6,7,8,9,10,11];let p=new Proxy(o,{get(t,k){print(k);return t[k]}});({...r}=p);r[11]",
];

#[test]
fn shared_instruction_budget() {
    for source in BUDGET {
        let code = script(source);
        let mut steps = 0;
        let result = code.execute_value_with_output(250, |_| steps += 1);
        assert!(
            matches!(result, Err(jsc_rs::interpreter::Error::BudgetExceeded(_))),
            "{source}: {result:?}"
        );
        assert!((1..12).contains(&steps), "{source}: {steps}");
        let mut steps = 0;
        assert_eq!(
            code.execute_value_with_output(10_000, |_| steps += 1)
                .unwrap()
                .to_number(),
            11.
        );
        assert_eq!(steps, 12);
    }
}

fn bounded_stress(name: &str, repetitions: usize) -> String {
    let root = PathBuf::from(env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let source = std::fs::read_to_string(root.join("JSTests/stress").join(name)).unwrap();
    assert!(source.len() < 10_000 && repetitions <= 24);
    assert_eq!(source.matches("testLoopCount").count(), 1);
    source.replace("testLoopCount", &repetitions.to_string())
}

#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_SOURCE and WEBKIT_RELEASE"]
fn native_rest_and_nullish_stores() {
    check(STORES, true);
    for source in [
        bounded_stress("object-rest-clone.js", 3),
        // Cycle through all three store forms, both bases and all four keys.
        bounded_stress("put-by-val-nullish-base-before-to-property-key.js", 24),
    ] {
        assert_eq!(native(&source), "");
        assert_eq!(output(&source), "");
    }
}

const STORES: &[(&str,&str)] = &[
    ("let key={toString(){throw 'wrong'}};let obj=null;
      let it={[Symbol.iterator](){return this},next(){print('next');return {}},return(){print('close');throw 1}};
      function ref(){print('key');return key}function value(){print('value');return 5}
      try{[obj[ref()]=value()]=it}catch(e){print(e.name)}
      try{({x:obj[ref()]}={get x(){return value()}})}catch(e){print(e.name)}",
      "key\nnext\nvalue\nclose\nTypeError\nkey\nvalue\nTypeError"),
    ("let k=Symbol('s');let src={get [k](){print('get');return 3}};function f({...r}){return r[k]}
      let a;({...a}=src);let {...b}=src;print(a[k],b[k],f(src))","get\nget\nget\n3 3 3"),
];

#[test]
fn rest_symbols_and_nullish_reference_order() {
    check(STORES, false);
}

// The full stress file also uses object coercion on the left of "in".
// Exercise its actual suspended destructuring statements independently
// of that operation in a derived constructor with an async arrow.
#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_SOURCE and WEBKIT_RELEASE"]
fn native_suspended_this_targets() {
    let source = bounded_stress("this-as-assignment-base-is-not-copied.js", 1);
    let assignments = source
        .lines()
        .filter(|line| line.contains("[this.a,") || line.contains("({ c: this.c }"))
        .collect::<Vec<_>>();
    assert_eq!(assignments.len(), 2);
    let probe=format!("class Base {{}} class Derived extends Base {{
        constructor(){{super();let self=this;(async()=>{{ {} print(this===self,this.a,this.b,this.c)}})()}}
    }} new Derived(); drainMicrotasks()", assignments.join("\n"));
    check(&[(&probe, "true 6 7 8")], true);
}

const NAME_CASES: &[(&str, &str)] = &[
    (
        "let a,b,c,d;[(a)=()=>1,b=()=>2]=[];({x:(c)=class{},y:d=class{}}={});print(a.name==='',b.name,c.name==='',d.name)",
        "true b true d",
    ),
    (
        "let a,b,c,d;[a=function named(){},(b)=function*(){}]=[];({x:c=async()=>1,y:(d)=async()=>2}={});print(a.name,b.name==='',c.name,d.name==='')",
        "named true c true",
    ),
];

#[test]
fn default_name_inference() {
    check(NAME_CASES, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_SOURCE and WEBKIT_RELEASE"]
fn native_parenthesized_targets() {
    check(NAME_CASES, true);
    let root = PathBuf::from(env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let source = std::fs::read_to_string(
        root.join("JSTests/stress/function-name-inference-parenthesized-assignment-target.js"),
    )
    .unwrap();
    assert_eq!(native(&source), "");
    assert_eq!(output(&source), "");
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_assignment_order_and_budget() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;
    for &(source, expected) in ASSIGN
        .iter()
        .chain(ABRUPT)
        .chain(HEADS)
        .chain(SCOPE)
        .chain(STORES)
        .chain(NAME_CASES)
    {
        let mut lines = vec![];
        execute_script_with_baseline_and_output(&script(source), 100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
    for source in BUDGET {
        let mut steps = 0;
        let result = execute_script_with_baseline_and_output(&script(source), 250, |_| steps += 1);
        assert!(
            matches!(result, Err(jsc_rs::interpreter::Error::BudgetExceeded(_))),
            "{source}"
        );
        assert!((1..12).contains(&steps), "{source}: {steps}");
    }
}
