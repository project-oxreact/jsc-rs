// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::bytecode::instructions;
use jsc_rs::compiler::{self, RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn eval(source: &str) -> RuntimeValue {
    script(source).execute_value(100_000).unwrap()
}

const CASES: &[(&str, &str)] = &[
    (
        r#"
        let x=[1], a='', b='', sum=0;
        try { for (let x of x) {} } catch(e) { a=e.name }
        try { for (const x of [1]) x++ } catch(e) { b=e.name }
        for (let x of [1,2]) sum+=(()=>++x)();
        print(a,b,sum,x[0]);
    "#,
        "ReferenceError TypeError 5 1",
    ),
    (
        r#"
        function run() {
            let key, value, out='';
            function iterate() {
                for (key in {a:1,b:2}) { const add=()=>out+=key; add() }
                for (value of [3,4]) { const push=()=>out+=value; push() }
            }
            iterate();
            print(out,key,value);
        }
        run();
    "#,
        "ab34 b 4",
    ),
    (
        r#"
        function run() {
            let result='';
            function step() { for (x of [1,2]) result+=x }
            step();
            result+=':'+x+':';
            let x;
            step();
            for (let i of [1,2]) {
                try { for (let y in (()=>y)()) {} } catch(e) { result+=i+e.name }
            }
            print(result,x);
        }
        run();
    "#,
        "12:2:121ReferenceError2ReferenceError 2",
    ),
    (
        r#"
        let result='';
        function step() { for (key in {a:1}) result+=key }
        try { step() } catch(e) { result+=e.name }
        let key;
        step();
        function local() {
            try { for (x of []) {} result+=x } catch(e) { result+=e.name }
            let x;
            try { for (y of [1]) {} } catch(e) { result+=e.name }
            const y=2;
        }
        local();
        print(result,key);
    "#,
        "ReferenceErroraReferenceErrorTypeError a",
    ),
    (
        r#"
        function run() {
            let o=new Object(), a=new Array(1,2), s='';
            Object.setPrototypeOf(o,{up:3});
            Object.freeze(o);
            function write() { 'use strict'; for (o.x of a) {} }
            for (const n of a) {
                const read=()=>n+o.up;
                try { write() } catch(e) { s+=e.name+read() }
            }
            print(s,o.x);
        }
        run();
    "#,
        "TypeError4TypeError5 undefined",
    ),
    (
        r#"
        function run() {
            let b=true;
            function fail() { for (let k in {a:1}) b.toFixed(2) }
            try { fail() } catch(e) { print(e.name,e.message) }
        }
        run();
    "#,
        "TypeError b.toFixed is not a function. (In 'b.toFixed(2)', 'b.toFixed' is undefined)",
    ),
    (
        r#"
        let o={a:1,b:2,c:3}, s='';
        for (const k in o) {
            if (k==='a') { delete o.b; o.b=9; o.d=4; }
            s+=k+o[k];
        }
        let a=[1,2,3]; a.extra=4;
        for (const k in a) { s+=k; a.length=1; }
        try { throw new Error('hidden') }
        catch(e) { e.visible=1; for (const k in e) s+=k; }
        print(s);
    "#,
        "a1b9c30extravisible",
    ),
    (
        r#"
        function raise(obj){throw obj;}
        let s='';
        for (const outer in {a:1,b:2}) {
            try {
                for (var inner in {x:1,y:2}) {
                    var saved={k:outer+inner};
                    raise(saved);
                }
            } catch(e) {
                if (e!==saved) throw 1;
                for (const k in e) s+=e[k];
            }
        }
        print(s,inner,saved.k);
    "#,
        "axbx x bx",
    ),
    (
        r#"
        let a=[1,2], o={}, i=0;
        function index(o,a) { a[0]=9; a[1]=8; return o.n++; }
        o.n=0;
        for (o[index(o,a)] of a) i++;
        print(o[0],o[1],o.n,i);
    "#,
        "1 8 2 2",
    ),
    (
        r#"
        let obj = {b:1, '02':2, 10:3, '':4, 2:5, a:6, b:7, 4294967295:8};
        let result = '';
        for (const key in obj) result += '[' + key + ':' + obj[key] + ']';
        print(result);
    "#,
        "[2:5][10:3][b:7][02:2][:4][a:6][4294967295:8]",
    ),
    (
        r#"
        let obj={a:1, b:2, c:3}, alias=obj, text='';
        for (let k in obj) {
            obj = null;
            if (k === 'a') { delete alias.b; alias.d=4; alias.c=9; }
            text += k + alias[k];
            k = 'changed';
        }
        print(text);
    "#,
        "a1c9",
    ),
    (
        r#"
        let a = [1,,undefined,4]; a.extra=9;
        let keys='', values='';
        for (let key in a) keys += key;
        for (let item of a) values += ':' + item;
        print(keys, values);
    "#,
        "023extra :1:undefined:undefined:4",
    ),
    (
        r#"
        let a = [1,,3], s='', alias=a;
        for (const value of a) {
            s+=value;
            if (value===1) {a[1]=2; delete a[2]; a[3]=4; a=[];}
            if (value===4) alias[4]=5;
            if (value===5) {alias[5]=6; alias.length=1;}
        }
        print(s, alias.length);
    "#,
        "12undefined45 1",
    ),
    (
        r#"
        let widths='', keys='';
        for (let s of 'A\ud800\udc00\ud800!\udfff') widths+=s.length;
        for (const k in 'A\ud800\udc00') keys+=k;
        print(widths, keys);
    "#,
        "12111 012",
    ),
    (
        r#"
        let calls=0, i=0, out=[], x=99;
        for (out[i++] of (calls++, [1,2,3])) {}
        for (out[i++] in {four:4}) {}
        for (out[i++] of []) {}
        for (let x of [4,5]) {x++; out[i++]=x;}
        print(calls, i, out[0],out[2],out[3],out[5],x);
    "#,
        "1 6 1 3 four 6 99",
    ),
    (
        r#"
        let text='';
        for (const key in {a:1,b:2,c:3}) {
            if (key==='b') continue;
            for (var value of '123') {
                if (value==='2') break;
                text += key+value;
            }
        }
        print(text,value);
    "#,
        "a1c1 2",
    ),
    (
        r#"
        let n=0;
        for (var k=(n+=1) in (n*=2,null)) ++n;
        for (k in undefined) ++n;
        for (k in 2) ++n;
        for (k in false) ++n;
        for (var unused of []) {var shadow=1;}
        print(n,k,unused,shadow);
    "#,
        "2 1 undefined undefined",
    ),
    (
        r#"
        function pick(a){for (let x of a) if (x) return x; return null;}
        function fail(x){if (x===2) throw x; return x;}
        let s='';
        try {for (const n of [1,2,3]) s+=fail(n);} catch(e) {s+='!'+e;}
        for(const k in {a:1,b:1}) {
            try {for(let x of [1,2]) {if (x===2) throw k;}}
            catch(e) {s+=e; continue;}
        }
        print(pick([,0,7,9]),s);
    "#,
        "7 1!2ab",
    ),
    (
        r#"
        let s='';
        for (let value of [null, undefined, 1, true, {0:1,length:1}]) {
            try {for (let x of value) s+='bad';}
            catch (e) {s+=e.name+',';}
        }
        print(s);
    "#,
        "TypeError,TypeError,TypeError,TypeError,TypeError,",
    ),
    (
        r#"
        function bad(){throw 11;}
        let a={}, s='';
        try {for (a[bad()] in {x:1}) s+='bad';} catch(e){s+=e;}
        try {for (let x of bad()) s+='bad';} catch(e){s+=e;}
        try {throw 3} catch (k) {for (var k in {ok:true}){} s+=k;}
        print(s, k);
    "#,
        "1111ok undefined",
    ),
    (
        r#"
        function f(o,n) {
            let s='';
            for(let k in o) {
                if (n) s+=f({x:1,y:2},n-1);
                s+=k;
            }
            return s;
        }
        print(f({a:1,b:2},1));
    "#,
        "xyaxyb",
    ),
    (
        r#"
        let keys='';
        var a=new Int32Array(4); a.foo=1; a.bar=2; for(var i=0;i<a.length;i++)a[i]=i;
        for(var k in a) keys+=k+'|';
        Uint8Array.prototype.x=1;
        Object.defineProperty(Uint8Array.prototype,'0',{value:'p',enumerable:true,configurable:true});
        var b=new Uint8Array([9,8]);
        for(var k in b) keys+=k+',';
        delete Uint8Array.prototype.x;
        delete Uint8Array.prototype[0];
        print(keys);
    "#,
        "0|1|2|3|foo|bar|0,1,x,",
    ),
    (
        r#"
        let out='';
        var b=new ArrayBuffer(8,{maxByteLength:16}); var a=new Uint8Array(b); a[0]=1;a[1]=2;a[2]=3;a[3]=4;
        for(var k in a){out+=k; if(k==='1') b.resize(2);}
        out+='|'+a.length+'|';
        var c=new ArrayBuffer(2,{maxByteLength:16}); var d=new Uint8Array(c); d[1]=9;
        for(var k in d){out+=k; if(k==='0') c.resize(4);}
        out+='|'+d.length;
        print(out);
    "#,
        "01|2|01|4",
    ),
    (
        r#"
        let out='';
        var e=new ArrayBuffer(4); var f=new Uint8Array(e); f.foo=1;
        for(var k in f){out+=k; if(k==='0') e.transfer();}
        out+='|'+f.length;
        print(out);
    "#,
        "0foo|0",
    ),
    (
        r#"
        if (typeof WebAssembly === 'undefined')
            print('no wasm');
        else {
            WebAssembly.foo = 1;
            let last;
            for (const k in WebAssembly) last = k;
            print(last);
        }
    "#,
        "foo",
    ),
];

#[test]
fn iteration_runs_on_the_vm() {
    for &(src, expected) in CASES {
        let mut lines = Vec::new();
        script(src)
            .execute_value_with_output(100_000, |values| {
                lines.push(
                    values
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap();
        assert_eq!(lines, [expected], "{src}");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_enumeration() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(src, _) in CASES {
        let run = |bin: &std::ffi::OsStr| {
            let out = Command::new("timeout")
                .arg("10")
                .arg(bin)
                .args(["-e", src])
                .output()
                .unwrap();
            assert!(
                out.status.success() && out.stderr.is_empty(),
                "{src}\n{out:?}"
            );
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(
            run(env!("CARGO_BIN_EXE_jsc").as_ref()),
            run(&native),
            "{src}"
        );
    }
}

#[test]
fn code_points_keep_unpaired_surrogates() {
    let mut items = Vec::new();
    script(r"for (const ch of '\ud800A\ud801\udc02\udfff') print(ch)")
        .execute_value_with_output(1000, |args| {
            items.push(args[0].as_utf16().unwrap().to_vec())
        })
        .unwrap();
    assert_eq!(
        items,
        [vec![0xd800], vec![65], vec![0xd801, 0xdc02], vec![0xdfff]]
    );
}

#[test]
fn completion_and_abrupt_exit() {
    for src in [
        "42; for (let x of []) x",
        "42; for(let k in {}) k",
        "42; for(const x of [1]) break;",
    ] {
        assert!(eval(src).as_scalar().unwrap().is_undefined(), "{src}");
    }
    assert_eq!(eval("for (let k in {a:1,b:2}) k").to_string(), "b");
    assert_eq!(eval("for (let x of [1,2]) {x+2; break;}").to_number(), 3.);
    assert!(
        matches!(script("for (let k in {a:1}) throw k").execute_value(100),
        Err(Error::Thrown{value,..}) if value.to_string()=="a")
    );
    assert!(matches!(script("for (let x of {}) {}").execute_value(100),
        Err(Error::Thrown{value,..}) if value.to_string().starts_with("TypeError:")));
}

#[test]
fn enumeration_bytecode_is_bounded_even_with_huge_sparse_lengths() {
    let code =
        script("let a=[]; a[4294967294]=42; for (let k in a) print(k); for(let x of a) break;");
    let ops = instructions(&code.bytecode().bytes)
        .map(|i| i.unwrap().opcode().name)
        .collect::<Vec<_>>();
    for op in [
        "op_get_property_enumerator",
        "op_enumerator_next",
        "op_iterator_open",
        "op_iterator_next",
    ] {
        assert!(ops.contains(&op));
    }
    let mut keys = Vec::new();
    code.execute_value_with_output(100, |args| keys.push(args[0].to_string()))
        .unwrap();
    assert_eq!(keys, ["4294967294"]);
    for src in [
        "let a=[];a.length=4294967295;for(let x of a){}",
        "let a=[0];for(let x of a) a[a.length]=x;",
        "for(;;)for(let k in {a:1})break;",
    ] {
        assert!(
            matches!(
                script(src).execute_value(200),
                Err(Error::BudgetExceeded(_))
            ),
            "{src}"
        );
    }
}

#[test]
fn typed_array_for_in_never_materializes_huge_index_lists() {
    let code = script(
        "let a=new Uint8Array(1<<20); let n=0; for(let k in a){n++; if(n===1) print(k); break;} \
         let b=new ArrayBuffer(1<<20,{maxByteLength:1<<20}); let c=new Uint8Array(b); b.resize(0); c.foo=1; \
         let keys=''; for(let k in c) keys+=k; print(keys);",
    );
    let mut lines = Vec::new();
    code.execute_value_with_output(100_000, |args| lines.push(args[0].to_string()))
        .unwrap();
    assert_eq!(lines, ["0", "foo"]);
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_for_in_typed_array_matches_native() {
    let root = std::path::PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE to the pinned WebKit checkout"),
    )
    .join("JSTests/stress/for-in-typed-array.js");
    let source = std::fs::read_to_string(&root).unwrap();
    let source = format!("var testLoopCount=2;\n{source}");
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let release = std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE");
    let lib = std::path::PathBuf::from(release).join("lib");
    let run = |bin: &std::ffi::OsStr, lib: Option<&std::path::Path>| {
        let mut command = Command::new("timeout");
        command.arg("20").arg(bin).args(["-e", &source]);
        if let Some(lib) = lib {
            command.env("LD_LIBRARY_PATH", lib);
        }
        let out = command.output().unwrap();
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{out:?}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        run(env!("CARGO_BIN_EXE_jsc").as_ref(), None),
        run(&native, Some(&lib))
    );
}

#[test]
fn lexical_and_unsupported_targets_are_checked() {
    // A name nothing declares is looked up when it runs, as the engine does.
    for src in ["for (const x of xs) {}", "for(let x of [1]){} x"] {
        let result = script(src).execute_value(100_000);
        assert!(matches!(result, Err(Error::Thrown { .. })), "{src}");
    }
    // Assigning to one is still refused when the script is compiled.
    for src in ["for (k in obj) {}", "for (missing in {}) {}"] {
        assert!(
            matches!(
                compile(&src.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Binding { .. })
            ),
            "{src}"
        );
    }
    // A call is no target: the engine throws when the loop runs, and so first for the name.
    for src in ["for(f() in {}){}", "function f(){} for(f() in {}){}"] {
        let result = script(src).execute_value(100_000);
        assert!(matches!(result, Err(Error::Thrown { .. })), "{src}");
    }
    assert_eq!(
        eval("let n=0;for(let x of [1,2]){try{continue}finally{n+=x}} n").to_number(),
        3.
    );
}

#[test]
fn heap_identity_survives_calls_and_collection() {
    let result = eval(
        "function first(a){for(let x of a)return x} let o={};o.self=o;let a=[o];for(let k in o){for(let i=0;i<1500;i++)({}); if (o[k]!==first(a))throw 1} first(a)",
    );
    let RuntimeValue::Object(ref object) = result else {
        panic!()
    };
    assert_eq!(
        result,
        object
            .get(&"self".encode_utf16().collect::<Vec<_>>())
            .unwrap()
    );
}
