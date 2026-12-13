// SPDX-License-Identifier: BSD-3-Clause
use std::process::{Command, Output};

fn run(source: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", source])
        .output()
        .unwrap()
}

#[test]
fn loop_and_output() {
    let out =
        run("let s=0; for(let i=0;i<100;i++)s+=i; print(s, Math.imul(-1,7), null, undefined, 1/0)");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"4950 -7 null undefined Infinity\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn shell_collection_preserves_live_objects_and_shadowing() {
    let out = run("let a={n:41}, calls=0; a.self=a;
        function collect(){return fullGC(++calls, Symbol())}
        let b=gc(++calls, 1n), c=collect();
        a.child={x:11};
        let d=edenGC(++calls, Symbol());
        print(typeof edenGC, Number.isInteger(d), d>0, a.child.x);
        print(typeof gc, typeof fullGC, calls, Number.isInteger(b), b>0, c>0);
        print(a.self===a,a.n+1);
        function shadow(gc,fullGC){return gc()+fullGC()}
        print(shadow(()=>7,()=>8))");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        out.stdout,
        b"function true true 11\nfunction function 3 true true true\ntrue 42\n15\n"
    );
    assert!(out.stderr.is_empty());
}

#[test]
fn private_method_brands_and_callbacks_survive_collection() {
    let out = run("function make(n){
          class C { #m(){return ++n} static has(o){return #m in o}
             static #s(){return n} static get value(){return this.#s()}
             ref(){return this.#m} }
          return new C
        }
        let a=make(40),b=make(5),m=a.ref(); fullGC();
        print(a.constructor.has(a),a.constructor.has(b),m===a.ref(),m());
        gc(); print(a.ref()(),a.constructor.value,b.ref()())");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"true false true 41\n42 42 6\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn private_fields_retain_closures_across_collection() {
    let out = run("function make(n){return ()=>++n}
        class C {
            #next=make(41); #data={text:'alive'};
            run(){print(this.#next(),this.#data.text)}
        }
        let c=new C, calls=0;
        noInline(C.prototype[(++calls,'run')]);
        gc(); c.run(); fullGC(); c.run(); print(calls)");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42 alive\n43 alive\n1\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn syntax_failure_precedes_execution() {
    let out = run("print(1); let a=;");
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("SyntaxError")
    );
}

#[test]
#[ignore = "requires the NATIVE_JSC shell"]
fn compare_shells() {
    let mut script = String::from("let a = 0; let b = 0;print(testLoopCount);");
    for left in [
        "1",
        "-0",
        "0.5",
        "NaN",
        "Infinity",
        "-2147483649",
        "null",
        "true",
        "undefined",
    ] {
        for right in ["-2", "0", "3.5", "false", "undefined"] {
            script.push_str(&format!("a={left};b={right};"));
            for op in [
                "+", "-", "*", "**", "/", "%", "<<", ">>", ">>>", "&", "|", "^", "==", "===", "!=",
                "!==", "<", ">", ">=", "<=", "&&", "||", "??",
            ] {
                script.push_str(&format!("print(a {op} b);"));
            }
            script.push_str("print(Math.pow(a,b),Math.max(a,b),Math.min(a,b),Math.ceil(a),Math.floor(b),Math.sign(a),Math.round(a),Math.sqrt(a),Math.imul(a,b));");
        }
    }
    script.push_str("for(let i=0;i<100;i++){if(i%3===0)continue;if(i>80)break;print(i*2)}");
    script.push_str("function raise(n){if(n) return raise(n-1); throw -0;} try {raise(15)}catch(e){print(1/e)} try {try{throw true}catch(x){var x=7;throw x}}catch(y){print(y)} print(x);");
    script.push_str("let c=0; a=0; b=null; print(a ??= ++c, a &&= ++c, b ??= ++c, b ||= ++c, a ||= ++c, c); print((a &&= 5)+(a=9));");
    script
        .push_str("let kept={n:42};kept.ref=kept;print(typeof gc,typeof fullGC,typeof edenGC,gc()>0,edenGC()>0,fullGC()>0,kept.ref.n);");
    let reference = || {
        Command::new(std::env::var_os("NATIVE_JSC").unwrap())
            .args(["-e", &script])
            .output()
            .unwrap()
    };
    let a = reference();
    assert!(a.status.success() && a.stderr.is_empty() && !a.stdout.is_empty());
    assert_eq!(a, reference());
    let b = run(&script);
    assert!(
        b.status.success(),
        "{:?}",
        String::from_utf8_lossy(&b.stderr)
    );
    assert!(b.stderr.is_empty());
    let native = String::from_utf8(a.stdout).unwrap();
    let rust = String::from_utf8(b.stdout).unwrap();
    for (index, (left, right)) in native.lines().zip(rust.lines()).enumerate() {
        assert_eq!(left, right, "line {index}");
    }
    assert_eq!(native.len(), rust.len());
    assert!(native == rust);
}

#[test]
fn exponentiation_semantics() {
    let out = run(
        "let x=2; x**=3**2; print(x, (-1)**Infinity, NaN**0, Math.pow(1,NaN)); print(1/((-0)**3), 1/((-0)**0.5), (-Infinity)**(-0.5), (-4)**0.5)",
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"512 NaN 1 NaN\n-Infinity Infinity 0 NaN\n");
}

#[test]
fn post_test_loop_runs_before_its_condition() {
    let out = run(
        "let n=0,s=0; do {n++;if(n==2)continue;s+=n;}while(n<2);debugger; do {var k=7; break;}while(++n);print(n,s,k)",
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"2 1 7\n");
}

#[test]
fn shell_optimization_controls_respect_shadowing() {
    let out = run(
        "function f(x){return x+1} noInline(f); noDFG(f); noFTL(f); neverInlineFunction(f); print(f(4));",
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"5\n");
    let out = run("function outer(){try{noInline(f)}catch(e){print(e.name)}
         const f=function f(x){return x+1}; print(noInline(f),f(4))} outer()");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"ReferenceError\nundefined 5\n");
    let out = run("function noInline(x){return x+3} print(noInline(4))");
    assert_eq!(out.stdout, b"7\n");
    assert!(!run("noInline(missing)").status.success());
    let out = run("function f(){return eval('6 * 7')} noInline(f);noDFG(f);
        noFTL(f);neverInlineFunction(f);print(f());
        try{noInline(missing)}catch(e){print(e.name)}");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\nReferenceError\n");
}

#[test]
fn exceptions_unwind_only_protected_calls() {
    let out = run(
        "function f(n){ if(n) return f(n-1); throw 42; } let e=3; try {try{ f(20) } catch(e) { throw e+1; }} catch(e){ print(e) } print(e);try {print(5)}catch{print(-1)} try {throw null} catch {print(6)}",
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"43\n3\n5\n6\n");
    let out = run("function g(){try {return 1} catch {return 2}} print(g()); throw -3;print(9)");
    assert!(!out.status.success());
    assert_eq!(out.stdout, b"1\n");
    assert_eq!(out.stderr, b"Exception: -3\n");
}

#[test]
fn budget_is_configurable_and_cannot_be_caught() {
    for n in ["0", "-1", "abc", "100"] {
        let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
            .args([
                "--max-instructions",
                n,
                "-e",
                "try{while(true){}}catch{print(1)}",
            ])
            .output()
            .unwrap();
        assert!(!out.status.success() && out.stdout.is_empty());
        let msg = String::from_utf8(out.stderr).unwrap();
        assert!(msg.contains(if n == "100" {
            "BudgetExceeded"
        } else {
            "positive integer"
        }));
    }
}

#[test]
fn thrown_errors_and_stack_exhaustion() {
    let out = run(
        "function f(){f()} try{f()}catch(e){print(e.name,e.message)} try{throw new TypeError('bad')}catch(e){print(e.name,e.message)} throw Error('stop')",
    );
    assert!(!out.status.success());
    assert_eq!(
        out.stdout,
        b"RangeError Maximum call stack size exceeded.\nTypeError bad\n"
    );
    assert_eq!(out.stderr, b"Exception: Error: stop\n");
}

fn native_shell() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("NATIVE_JSC") {
        return std::path::PathBuf::from(path);
    }
    if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
        return std::path::PathBuf::from(release).join("bin").join("jsc");
    }
    panic!("set NATIVE_JSC or WEBKIT_RELEASE to the pinned jsc shell");
}

#[test]
#[ignore = "requires NATIVE_JSC or WEBKIT_RELEASE"]
fn array_builtins_match_native() {
    let script = r#"
let a=[1,,3];
print(Array.isArray(a), Array.isArray({}), Array.isArray(null), Array.isArray("x"), Array.isArray([]));
print(a.length, a.join("-"), a.join(), a.join(""));
print(a.push(4,5), a.length, a.join(","));
print(a.pop(), a.length, a.join(","));
print(a.shift(), a.length, a.join(","));
print(a.unshift(9,8), a.length, a.join(","));
print(a.reverse()===a, a.length, a.join(","));
let b=[1,,,4]; b.reverse(); print(b.length, 1 in b, 2 in b, b.join(","));
let c=[undefined,null,1]; print(c.join("-"));
let n=0; print([n++,2].push(n++,n++), n);
let m=0; print([m++,2].unshift(m++), m);
let cyclic=[1];cyclic.push(cyclic);try {cyclic.join("-")} catch(e){print(e.name,e.message)}
let nested=[[1,2],[3]]; print(nested.join("|"));
print(nested.toString(), nested.valueOf() === nested, String(nested), [1,2].join(["a","b"]));
print([null, , undefined, 4].toString("ignored"));
let h=[]; let count=0; while(count<3){h.push(count); count++;} print(h.length,h.join(","));
"#;
    let native = Command::new(native_shell())
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(
        native.status.success() && native.stderr.is_empty(),
        "{native:?}"
    );
    let ours = run(script);
    assert!(
        ours.status.success(),
        "{}",
        String::from_utf8_lossy(&ours.stderr)
    );
    assert!(ours.stderr.is_empty());
    assert_eq!(ours.stdout, native.stdout);
}

#[test]
fn joins_share_large_separators_and_throw_on_logical_overflow() {
    let result = run(r#"
        let s = "x";
        let n = 0;
        try {
            while (n < 31) { s = ["", "", ""].join(s); n++; }
        } catch (e) { print(n, s.length, e.name, e.message); }
    "#);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"30 1073741824 RangeError Out of memory\n");
}

const SHELL_INTRINSICS: &str = r#"
let n=0, obj={};
print(typeof OSRExit,typeof isFinalTier,typeof fiatInt52);
print(OSRExit(n++),predictInt32(n++),isFinalTier(n++),n);
print(isInt32(),isInt32(-1,0,2147483647),isInt32(0,-0),isInt32(2147483648),isInt32(1n),isInt32(obj));
print(isPureNaN(),isPureNaN(NaN,0/0),isPureNaN("NaN"),isPureNaN(NaN,1),isPureNaN(undefined));
print(fiatInt52(obj,n++)===obj, fiatInt52(),fiatInt52(-0)===0,n);
function shadow(OSRExit,fiatInt52){print(OSRExit(1),fiatInt52(2))}
shadow(x=>x+10,x=>x+20);
print(typeof numberOfDFGCompiles,numberOfDFGCompiles(),numberOfDFGCompiles(undefined));
print(numberOfDFGCompiles(shadow,n++),n);
function count(numberOfDFGCompiles){return numberOfDFGCompiles(4)}
print(count(x=>x+1));
"#;

#[test]
fn interpreter_intrinsics_preserve_tags_and_evaluate_arguments() {
    let out = run(SHELL_INTRINSICS);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"function function function\nundefined undefined false 3\ntrue true false false false false\ntrue true false false false\ntrue undefined true 4\n11 22\nfunction undefined 0\n0 5\n5\n");
}

#[test]
#[ignore = "requires NATIVE_JSC or WEBKIT_RELEASE"]
fn interpreter_intrinsics_match_native() {
    let native = Command::new(native_shell())
        .args(["-e", SHELL_INTRINSICS])
        .output()
        .unwrap();
    let rust = run(SHELL_INTRINSICS);
    assert!(
        native.status.success() && native.stderr.is_empty(),
        "{native:?}"
    );
    assert!(rust.status.success() && rust.stderr.is_empty(), "{rust:?}");
    assert_eq!(rust.stdout, native.stdout);
}

#[test]
fn dollar_vm_is_a_runtime_reference_error() {
    let caught = run("try{$vm.ftlTrue()}catch(e){print(e.name+'|'+e.message)}");
    assert!(
        caught.status.success() && caught.stderr.is_empty(),
        "{caught:?}"
    );
    assert_eq!(caught.stdout, b"ReferenceError|Can't find variable: $vm\n");

    let uncaught = run("print($vm)");
    assert!(!uncaught.status.success());
    assert!(uncaught.stdout.is_empty());
    assert_eq!(
        uncaught.stderr,
        b"Exception: ReferenceError: Can't find variable: $vm\n"
    );
}
