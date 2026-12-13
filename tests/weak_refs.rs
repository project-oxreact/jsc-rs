// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

// Where cleanup order matters, register the same target several times.
// Distinct targets can be discovered by different collections.
const REGISTRY_CASES: &[(&str, &str)] = &[
    (
        r#"let registry = new FinalizationRegistry(value => {
            print("cleanup", value);
            Promise.resolve().then(() => print("from cleanup"));
        });
        setTimeout(() => print("timer"), 0);
        function add() { registry.register({}, 123); }
        add();
        releaseWeakRefs();
        gc();
        gc();
        Promise.resolve().then(() => print("microtask"));
        print("script");"#,
        "script\nmicrotask\ncleanup 123\nfrom cleanup\ntimer",
    ),
    (
        "let p=FinalizationRegistry.prototype,r=new FinalizationRegistry(()=>{});print(p.register.name,p.register.length,p.unregister.length);for(let a of [()=>new FinalizationRegistry(3),()=>r.register(12),()=>r.register(r,r),()=>r.register({},2,0),()=>r.unregister(),()=>p.unregister.call(1,{}),()=>p.register.call({})])try{a()}catch(e){print(e.message)}",
        "register 2 1\nFirst argument to FinalizationRegistry should be a function\nregister requires an object or a non-registered symbol as the target\nregister expects the target object and the holdings parameter are not the same. Otherwise, the target can never be collected\nregister requires an object or a non-registered symbol as the unregistration token\nunregister requires an object or a non-registered symbol as the unregistration token\nCalled FinalizationRegistry function on non-object\nCalled FinalizationRegistry function on a non-FinalizationRegistry object",
    ),
    (
        "let F=FinalizationRegistry,p=F.prototype;class Sub extends F{}let r=new Sub(()=>{});print(F.name,F.length,r instanceof F,r instanceof Sub,p.constructor===F,Object.prototype.toString.call(r));for(let pair of [[globalThis,'FinalizationRegistry'],[F,'prototype'],[p,'constructor'],[p,'register'],[p,'unregister'],[p,Symbol.toStringTag]]){let d=Object.getOwnPropertyDescriptor(pair[0],pair[1]);print(d.writable,d.enumerable,d.configurable)}try{F(()=>{})}catch(e){print(e.message)}",
        "FinalizationRegistry 1 true true true [object FinalizationRegistry]\ntrue false true\nfalse false false\ntrue false true\ntrue false true\ntrue false true\nfalse false true\ncalling FinalizationRegistry constructor without new is invalid",
    ),
    (
        "let g=createGlobalObject(),r=new g.FinalizationRegistry(()=>{}),p=FinalizationRegistry.prototype;print(r instanceof g.FinalizationRegistry,r instanceof FinalizationRegistry);for(let t of [{},Symbol(),Symbol.iterator]){print(p.register.call(r,t,1,t));p.register.call(r,{},2,t);print(p.unregister.call(r,t),p.unregister.call(r,t))}for(let a of [()=>r.unregister(Symbol.for('x')),()=>r.register(Symbol.for('x'),0),()=>r.register({},0,Symbol.for('x')),()=>r.register(Symbol.iterator,Symbol.iterator),()=>r.register.call(new Proxy(r,{}),{})])try{a()}catch(e){print(e instanceof g.TypeError)}",
        "true false\nundefined\ntrue false\nundefined\ntrue false\nundefined\ntrue false\ntrue\ntrue\ntrue\ntrue\ntrue",
    ),
    (
        "let r=new FinalizationRegistry(x=>print('cleanup',x));function add(){let k={};r.register(k,1);r.register(k,2);r.register(k,3)}add();releaseWeakRefs();gc();gc();print('gc');Promise.resolve().then(()=>print('promise'));drainMicrotasks();print('drained')",
        "gc\npromise\ndrained\ncleanup 3\ncleanup 2\ncleanup 1",
    ),
    (
        "let r=new FinalizationRegistry(x=>print('cleanup',x));function add(){r.register({},1)}add();gc();r=null;gc();print('end')",
        "end",
    ),
    (
        "let r=new FinalizationRegistry(x=>{print('cleanup',x);if(x===2){add(3);gc();Promise.resolve().then(()=>print('job'))}});function add(x){let k={};if(x===2)r.register(k,1);r.register(k,x)}add(2);releaseWeakRefs();gc();gc();print('end')",
        "end\ncleanup 2\ncleanup 3\ncleanup 1\njob",
    ),
    (
        "let t={}, r=new FinalizationRegistry(x=>{print('cleanup',x);if(x===2)print(r.unregister(t))});function add(){let k={};r.register(k,1,t);r.register(k,2,t)}add();releaseWeakRefs();gc();gc();print('end')",
        "end\ncleanup 2\ntrue",
    ),
    (
        "let token={},r=new FinalizationRegistry(x=>print('unexpected'));function add(){r.register({},1,token)}add();releaseWeakRefs();gc();gc();print(r.unregister(token),r.unregister(token));Promise.resolve().then(()=>print('ok'))",
        "true false\nok",
    ),
    (
        "function make(n){return new FinalizationRegistry(function cleanup(x){'use strict';gc();print(this===cleanup,arguments.length,x.id+n)})}let r=make(5);function add(){let x={id:2};let t={};r.register(t,x,t)}add();releaseWeakRefs();gc();gc();print('end')",
        "end\ntrue 1 7",
    ),
    (
        "let r=new FinalizationRegistry(x=>print(x)),w;function add(){let k={};w=new WeakRef(k);r.register(k,'collected')}add();gc();print(!!w.deref());releaseWeakRefs();gc();print(w.deref());print('end')",
        "true\nundefined\nend\ncollected",
    ),
    (
        "let x={},r=new FinalizationRegistry(x=>print('unexpected'));r.register(x,{back:x});let w=new WeakRef(x);x=null;releaseWeakRefs();gc();print(!!w.deref())",
        "true",
    ),
    (
        "let g=createGlobalObject(),f=g.Function('x','print(x,this instanceof Function)');let r=new FinalizationRegistry(f);function add(){r.register({},42)}add();releaseWeakRefs();gc();gc();print('end')",
        "end\n42 true",
    ),
    (
        "let callback=new Proxy(function(){},{apply(f,t,a){print(t===callback,t===f,a.length,a[0])}});let r=new FinalizationRegistry(callback);function add(){r.register({},3)}add();releaseWeakRefs();gc();gc();print('end')",
        "end\ntrue false 1 3",
    ),
    (
        "let r=new FinalizationRegistry((function(a,b){print(this.x,a,b)}).bind({x:1},2));function add(){r.register({},3)}add();releaseWeakRefs();gc();gc();print('end')",
        "end\n1 2 3",
    ),
    (
        "let p=new Proxy(function(){},{get(t,k){print(k);throw 7}});for(let f of [1,()=>{}])try{Reflect.construct(FinalizationRegistry,[f],p)}catch(e){print(e===7||e instanceof TypeError)}",
        "true\nprototype\ntrue",
    ),
    (
        "let r=new FinalizationRegistry(()=>{});function add(){r.register({},0)}add();releaseWeakRefs();gc();gc();print(finalizationRegistryLiveCount(r),finalizationRegistryDeadCount(r));for(let f of [finalizationRegistryLiveCount,finalizationRegistryDeadCount])try{print(f.name,f.length);f({})}catch(e){print(e.message)}",
        "0 1\nfinalizationRegistryLiveCount 0\nfirst argument is not a finalizationRegistry\nfinalizationRegistryDeadCount 0\nfirst argument is not a finalizationRegistry",
    ),
    (
        "let t={},r=new FinalizationRegistry(x=>{print(x);counts()});function counts(){print(finalizationRegistryLiveCount(r),finalizationRegistryDeadCount(r))}function add(){let a={},b={};r.register(a,'one',t);r.register(b,'two');counts()}add();releaseWeakRefs();gc();gc();counts();print(r.unregister(t));counts()",
        "2 0\n0 2\ntrue\n0 1\ntwo\n0 0",
    ),
    (
        "let g=createGlobalObject(),F=function(){};F.prototype=1;let target={},w=Reflect.construct(g.WeakRef,[target],F),r=Reflect.construct(g.FinalizationRegistry,[()=>{}],F);print(w instanceof WeakRef,r instanceof FinalizationRegistry,WeakRef.prototype.deref.call(w)===target);let G=g.Function('');G.prototype=null;print(Reflect.construct(WeakRef,[target],G) instanceof g.WeakRef,Reflect.construct(FinalizationRegistry,[()=>{}],G) instanceof g.FinalizationRegistry)",
        "true true true\ntrue true",
    ),
    (
        "let r=new FinalizationRegistry(x=>print(typeof x,x===undefined));function add(){let k={};r.register(k);r.register(k,null);r.register(k,false)}add();releaseWeakRefs();gc();gc();print('end')",
        "end\nboolean false\nobject false\nundefined true",
    ),
    (
        "let w=new WeakRef(Symbol('local'));gc();print(typeof w.deref());releaseWeakRefs();gc();gc();print(w.deref());let r=new FinalizationRegistry(x=>print(x));function add(){r.register(Symbol('target'),'symbol')}add();releaseWeakRefs();gc();gc();print('end')",
        "symbol\nundefined\nend\nsymbol",
    ),
];

const CASES: &[(&str, &str)] = &[
    (
        "let k={};let w=new WeakRef(k);k=null;gc();print(!!w.deref());releaseWeakRefs();gc();print(!!w.deref())",
        "true\nfalse",
    ),
    (
        "function make(payload){let host={};let worker=()=>host;void arguments[0];return [worker,new WeakRef(payload)]}let a=make({});$.clearKeptObjects();$.gc();print(a[1].deref(),typeof a[0]())",
        "undefined object",
    ),
    (
        "function make(x){return [()=>arguments[0],new WeakRef(x)]}let a=make({});releaseWeakRefs();gc();print(a[1].deref()===a[0]())",
        "true",
    ),
    (
        "let W=WeakRef,p=W.prototype,k={},r=new W(k);print(W.name,W.length,p.constructor===W,p.deref.name,p.deref.length,p.deref.call(r)===k,Object.prototype.toString.call(r));for(let pair of [[globalThis,'WeakRef'],[W,'prototype'],[p,'constructor'],[p,'deref'],[p,Symbol.toStringTag]]){let d=Object.getOwnPropertyDescriptor(pair[0],pair[1]);print(d.writable,d.enumerable,d.configurable)}",
        "WeakRef 1 true deref 0 true [object WeakRef]\ntrue false true\nfalse false false\ntrue false true\ntrue false true\nfalse false true",
    ),
    (
        "for(let k of [Symbol(),Symbol.iterator,()=>1,new Proxy({},{})]) { let w=new WeakRef(k);print(w.deref()===k) }for(let k of [Symbol.for('x'),0,null,undefined])try{new WeakRef(k)}catch(e){print(e instanceof TypeError)}try{WeakRef({})}catch(e){print(e.message)}for(let o of [1,{},new Proxy(new WeakRef({}),{})])try{WeakRef.prototype.deref.call(o)}catch(e){print(e.message)}",
        "true\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ncalling WeakRef constructor without new is invalid\nCalled WeakRef function on non-object\nCalled WeakRef function on a non-WeakRef object\nCalled WeakRef function on a non-WeakRef object",
    ),
    (
        "class Child extends WeakRef{} let k={},w=new Child(k);print(w instanceof Child,w instanceof WeakRef,w.deref()===k);let g=createGlobalObject();let f=new g.WeakRef(k);print(f instanceof g.WeakRef,f instanceof WeakRef,w.deref.call(f)===k);let C=new Proxy(function(){},{get(t,p){print(p);throw 9}});for(let x of [1,k])try{Reflect.construct(WeakRef,[x],C)}catch(e){print(e===9||e instanceof TypeError)}",
        "true true true\ntrue false true\ntrue\nprototype\ntrue",
    ),
    (
        "function make(){return new WeakRef({n:1})}let w=make();function alive(){return !!w.deref()}gc();print(alive());print(releaseWeakRefs.name,releaseWeakRefs.length,releaseWeakRefs());gc();print(!!w.deref());",
        "true\nreleaseWeakRefs 0 undefined\nfalse",
    ),
    (
        "function make(){return new WeakRef({n:1})}let w=make();Promise.resolve().then(()=>{gc();print('p1',!!w.deref())}).then(()=>{gc();print('p2',!!w.deref())});drainMicrotasks();gc();print('after',!!w.deref())",
        "p1 true\np2 true\nafter false",
    ),
    (
        "function make(){return new WeakRef({})}function touch(r){return !!r.deref()}let w=make();$.clearKeptObjects();print(touch(w));$.gc();print(touch(w));$.clearKeptObjects();$.gc();print(touch(w))",
        "true\ntrue\nfalse",
    ),
    (
        "let w;{let k={};w=new WeakRef(k)} releaseWeakRefs();gc();gc();print(!!w.deref())",
        "false",
    ),
    (
        "let w;function f(){let k={};let fn=()=>k;w=new WeakRef(fn);k.fn=fn}f();releaseWeakRefs();gc();gc();print(!!w.deref())",
        "false",
    ),
    (
        "let w=new WeakRef({a:1});releaseWeakRefs();gc();gc();print(!!w.deref())",
        "false",
    ),
    (
        "let w;function make(){let x={};let cb=()=>x;w=new WeakRef(x);x.cb=cb}make();releaseWeakRefs();gc();gc();print(w.deref())",
        "undefined",
    ),
    (
        "let w;function add(){let r=new FinalizationRegistry(()=>print(\"unreachable\"));w=new WeakRef(r);r.register({},8)}add();releaseWeakRefs();gc();gc();print(w.deref())",
        "undefined",
    ),
    (
        "function make(k){return [()=>k,new WeakRef(k)]}let a=make({v:1});releaseWeakRefs();gc();print(a[0]().v);a[0]=null;gc();gc();print(a[1].deref())",
        "1\nundefined",
    ),
    (
        "let w,read;{let k={};w=new WeakRef(k);read=()=>k}releaseWeakRefs();gc();print(w.deref()===read())",
        "true",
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
fn weak_refs() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_weak_refs() {
    for &(source, expected) in CASES {
        compare(source, expected);
    }
}

fn compare(source: &str, expected: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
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
    assert_eq!(output(source), expected, "{source}");
    assert_eq!(
        expected,
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn native_arguments_retention() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let source = std::fs::read_to_string(
        root.join("JSTests/stress/arguments-not-captured-by-other-binding.js"),
    )
    .unwrap();
    assert!(source.contains("i < 200"));
    // Both engines collect explicitly. Bound the unrelated allocation churn.
    compare(&source.replace("i < 200", "i < 4"), "");
}

#[test]
fn registries() {
    for &(source, expected) in REGISTRY_CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_registries() {
    for &(source, expected) in REGISTRY_CASES {
        compare(source, expected);
    }
}

const THROWING: &str = "let r=new FinalizationRegistry(x=>{print('cleanup',x);throw 8});function add(){let k={};r.register(k,1);r.register(k,2)}add();releaseWeakRefs();gc();gc();print('done')";

fn throwing_output() -> String {
    let mut lines = Vec::new();
    let result = script(THROWING).execute_value_with_output(100_000, |args| {
        lines.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    });
    let Err(jsc_rs::interpreter::Error::Thrown { value, .. }) = result else {
        panic!("expected cleanup to throw, saw {result:?}")
    };
    lines.push(format!("Exception: {value}"));
    lines.join("\n")
}

#[test]
fn abrupt_cleanup_stops_before_the_next_holding() {
    assert_eq!(throwing_output(), "done\ncleanup 2\nException: 8");
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_abrupt_cleanup() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let result = Command::new("timeout")
        .arg("20s")
        .arg(native)
        .args(["-e", THROWING])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim_end(),
        throwing_output()
    );
}

#[test]
fn cleanup_uses_remaining_instruction_budget() {
    let code = script(
        "let r=new FinalizationRegistry(x=>{print(x);for(let i=0;i<48;i++)x+=i});function add(){r.register({},1)}add();gc()",
    );
    let mut entered = false;
    let result = code.execute_value_with_output(300, |_| entered = true);
    assert!(entered);
    assert!(matches!(
        result,
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    code.execute_value_with_output(10_000, |_| {}).unwrap();
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn native_tokens_and_registered_symbols() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    for name in [
        "weak-ref-registered-symbol",
        "finalization-registry-registered-symbol",
        "finalization-registry-dead-token-key-is-pruned",
    ] {
        let mut source = std::fs::read_to_string(root.join(format!("{name}.js"))).unwrap();
        if name == "finalization-registry-dead-token-key-is-pruned" {
            // Keep both explicit collections and all eight registrations.
            // Limit the unrelated object allocation loop on both engines.
            assert!(source.contains("i < 10000"));
            source = source.replace("i < 10000", "i < 16");
        }
        compare(&source, "");
    }
}
