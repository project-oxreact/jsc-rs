// SPDX-License-Identifier: BSD-3-Clause
use std::{env, ffi::OsStr, process::Command};

// Independent reductions of Test262 language/expressions/compound-assignment/
// left-hand-side-property-reference-topropertykey-once-{add,bitor,mult}.js
// and language/statements/*/let-{block,identifier}-with-newline.js.
const CASES: &[(&str, &str)] = &[
    (
        r#"var count=0,prop={toString:function(){count++;return "p";}},base={p:2};base[prop]+=3;print(count,base.p)"#,
        "1 5",
    ),
    (
        r#"var k={toString(){print("key");return "p"}},b={p:2};function rhs(){print("rhs");return 3}b[k]+=rhs();print(b.p)"#,
        "key\nrhs\n5",
    ),
    (
        r#"var name="x",k={toString(){print("key");return name}},
        o={get x(){print("get");return 3},set x(v){print("set",v)}};
        o[k]*=(name="y",print("rhs"),4);print(o.y)"#,
        "key\nget\nrhs\nset 12\nundefined",
    ),
    (
        r#"var k={toString(){print("key");return "x"}},b={x:2},o=new Proxy(b,{
            get(t,p){print("get",p);return t[p]},
            set(t,p,v){print("set",p,v);t[p]=v;return true}
        });o[k]+=(print("rhs"),3);print(b.x)"#,
        "key\nget x\nrhs\nset x 5\n5",
    ),
    (
        r#"var a={x:2},b=a,k="x";a[k]+=(a={},k="z",3);print(b.x,a.z)"#,
        "5 undefined",
    ),
    (
        r#"var s=Symbol(),k={[Symbol.toPrimitive](h){print(h);return s}},o={[s]:2};
        o[k]|=1;print(o[s])"#,
        "string\n3",
    ),
    (
        r#"var k={toString(){print("key");return "x"}},o={x:1};
        print(o[k]++,++o[k]);o[k]=(print("rhs"),4);print(o.x)"#,
        "key\nkey\n1 3\nrhs\nkey\n4",
    ),
    (
        r#"var k={toString(){print("key");return "x"}},o={x:1};
        o[k]||=print("bad");o[k]??=print("bad");o[k]&&=2;print(o.x)"#,
        "key\nkey\nkey\n2",
    ),
    (
        r#"var k={toString(){throw "key"}};
        try {null[(print("expr"),k)]+=print("bad")}catch(e){print(e.name)}
        try {({})[k]+=print("bad")}catch(e){print(e)}"#,
        "expr\nTypeError\nkey",
    ),
    ("if(false) let\nx=1;print(x,globalThis.x)", "1 1"),
    // The same spelling can resolve to a local in the loop and to a
    // sloppy global in other scopes, even without a globalThis reference.
    (
        "function set(){i=6} function read(){return i}set();for(let i=0;i<2;i=i+1){}print(read(),delete i,typeof i)",
        "6 true undefined",
    ),
    (
        "let f;for(let i=0;i<2;i=i+1){if(!i) f=()=>i}i=42;print(f(),i)",
        "0 42",
    ),
    (
        "'use strict';let n=0;for(let i=0;i<3;i=i+1)n=n+i;try{i=(print('rhs'),4)}catch(e){print(e.name,n)}",
        "rhs\nReferenceError 3",
    ),
    (
        "try{if(true) let\nx=1}catch(e){print(e.name,typeof x)}",
        "ReferenceError undefined",
    ),
    (
        "'use strict';try{unbound=1}catch(e){print(e.name)}",
        "ReferenceError",
    ),
    (
        "var let=0;while(false) let\n{print(1)} for(var a in {}) let\n{print(2)} label: let\n{print(3)} for(var b of []) let\ny=4;print(y)",
        "1\n2\n3\n4",
    ),
    (
        r#"for(var s of ["if(false) let\n[x]=1","if(false) let x=1","'use strict';if(false) let\nx=1"])try{eval(s)}catch(e){print(e.name)}"#,
        "SyntaxError\nSyntaxError\nSyntaxError",
    ),
    // Test262 annexB/language/expressions/assignmenttargettype. A call
    // completes before the reference fails, even when named "async".
    (
        r#"function async(){print("call");return {valueOf(){print("converted")}}}
        try{async()=print("rhs")}catch(e){print(e.name)}
        try{(async())+=print("rhs")}catch(e){print(e.name)}
        try{++async()}catch(e){print(e.name)}
        try{async()--}catch(e){print(e.name)}"#,
        "call\nReferenceError\ncall\nReferenceError\ncall\nReferenceError\ncall\nReferenceError",
    ),
    (
        r#"function f(){print("call")}
        try{for(f() in (print("rhs"),{})){print("body")}}catch(e){print(e.name)}
        try{for(f() of (print("rhs"),[])){print("body")}}catch(e){print(e.name)}
        function fail(){throw "inner"}
        try{fail()=print("rhs")}catch(e){print(e)}"#,
        "call\nReferenceError\ncall\nReferenceError\ninner",
    ),
    (
        r#"function f(){print("called")}
        for(var s of ["'use strict';f()=1","'use strict';f()++","f() ||= 2","f?.()=3","[f()]=[]"])
            try{eval(s)}catch(e){print(e.name)}"#,
        "SyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError",
    ),
    // Test262 annexB/language/statements/labeled/function-declaration.js
    (
        "print(typeof g);a:b:function g(){return 3}print(g());{l:function h(){return 4}}print(h())",
        "function\n3\n4",
    ),
    // Test262 grammar-field-named-set-followed-by-generator-asi.js
    (
        "class C {get\n*m(){yield 2} static set\n*n(){yield 3}}var c=new C();print(c.hasOwnProperty('get'),C.hasOwnProperty('set'),c.m().next().value,c.n().next().value)",
        "true true 2 3",
    ),
    // Test262 language/expressions/delete/super-property-method.js
    (
        r#"class X {get x(){print("get")}}
        class Y extends X {m(){
            try{delete super.x}catch(e){print(e.name)}
            try{delete super[(print("expr"),{toString(){print("key");return "x"}})]}catch(e){print(e.name)}
            try{delete super[fail()]}catch(e){print(e)}
        }}
        function fail(){throw "inner"}new Y().m()"#,
        "ReferenceError\nexpr\nReferenceError\ninner",
    ),
    // Test262 language/expressions/generators/scope-name-var-open-strict.js
    (
        r#""use strict";var g=42,change,read;
        var f=function* g(a=()=>{g=1}){change=a;read=()=>g;try{g=(print("rhs"),2)}catch(e){print(e.name)}};
        f().next();try{change()}catch(e){print(e.name)}print(read()===f,g)"#,
        "rhs\nTypeError\nTypeError\ntrue 42",
    ),
    (
        "var f=function g(){print(g=(print('rhs'),7),g===f)};f()",
        "rhs\n7 true",
    ),
    // Test262 compound-assignment-operator-calls-putvalue-lref--v--13.js
    (
        r#"Object.defineProperty(this,"x",{configurable:true,get(){print("get");delete this.x;return 2}});
        (function(){"use strict";try{x-=(print("rhs"),1)}catch(e){print(e.name)}})();print("x" in this)"#,
        "get\nrhs\nReferenceError\nfalse",
    ),
    (
        r#"Object.defineProperty(this,"x",{configurable:true,get(){delete this.x;return 2}});
        x-=1;print(x)"#,
        "1",
    ),
];

fn replay(shell: impl AsRef<OsStr>) {
    // Test262 language/statements/function/S13.2.1_A1_T1.js nests 32
    // immediately invoked functions. Count the returning outer calls.
    let nested = format!(
        "var n=0;{}(function(){{}})();{}print(n)",
        "(function(){".repeat(31),
        "n++})();".repeat(31)
    );
    for (source, expected) in CASES.iter().copied().chain([(nested.as_str(), "31")]) {
        let output = Command::new(&shell).args(["-e", source]).output().unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{source}: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{expected}\n"),
            "{source}"
        );
    }
}

#[test]
fn references() {
    replay(env!("CARGO_BIN_EXE_jsc"));
}

#[test]
#[ignore = "requires pinned NATIVE_JSC"]
fn native_references() {
    replay(env::var_os("NATIVE_JSC").unwrap());
}
