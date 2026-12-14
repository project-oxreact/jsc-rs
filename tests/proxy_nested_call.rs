// SPDX-License-Identifier: BSD-3-Clause
//! Ordinary calls through nested proxies. A missing outer apply trap forwards
//! through the VM call stack to the inner apply trap or the real callable,
//! preserving thisArg, spread arguments, revocation and exceptions. Native
//! callable targets that the proxy model cannot represent stay explicit.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + f()); } catch (e) { print(label + ":" + e.name + "|" + e.message); } }
var log=[];
var inner=new Proxy(function(a,b){ log.push("t:"+a+":"+b); return this&&this.tag ? this.tag+":"+a+":"+b : a+":"+b; }, {
  apply(t,th,args){ log.push("ia:"+(th&&th.tag)+":"+args.length); return Reflect.apply(t,th,args); }
});
var outer=new Proxy(inner,{});
show("direct", function(){ log=[]; return outer(1,2)+"|"+log.join(","); });
show("thisArg", function(){ log=[]; return outer.call({tag:"x"},3,4)+"|"+log.join(","); });
show("spread", function(){ log=[]; return outer(...[5,6])+"|"+log.join(","); });
show("reflect", function(){ log=[]; return Reflect.apply(outer,{tag:"y"},[7,8])+"|"+log.join(","); });
var mid=new Proxy(inner,{});
var top=new Proxy(mid,{});
show("two-level", function(){ log=[]; return top.call({tag:"z"},9,10)+"|"+log.join(","); });
var plainTarget=function(a,b){ log.push("plain:"+(this&&this.tag)+":"+a); return a+b; };
var noTrapInner=new Proxy(plainTarget,{});
var noTrapOuter=new Proxy(noTrapInner,{});
show("no-traps", function(){ log=[]; return noTrapOuter.call({tag:"q"},11,12)+"|"+log.join(","); });
var strict=function(){ "use strict"; log.push(typeof this); return typeof this; };
var sloppy=function(){ log.push(typeof this); return typeof this; };
show("strict-this", function(){ log=[]; var p=new Proxy(strict,{}); var o=new Proxy(p,{}); return o.call(1)+"|"+log.join(","); });
show("sloppy-this", function(){ log=[]; var p=new Proxy(sloppy,{}); var o=new Proxy(p,{}); return o.call(1)+"|"+log.join(","); });
show("apply-getter", function(){ log=[]; var h={}; Object.defineProperty(h,"apply",{ get(){ log.push("get"); return function(t,th,a){ log.push("a:"+(th&&th.tag)+":"+a.length); return Reflect.apply(t,th,a); }; } }); var o=new Proxy(inner,h); return o.call({tag:"g"},13,14)+"|"+log.join(","); });
show("apply-getter-undefined", function(){ log=[]; var h={}; Object.defineProperty(h,"apply",{ get(){ log.push("get"); return undefined; } }); var o=new Proxy(inner,h); return o(1,2)+"|"+log.join(","); });
show("apply-getter-throws", function(){ log=[]; var h={}; Object.defineProperty(h,"apply",{ get(){ throw new EvalError("getter"); } }); var o=new Proxy(inner,h); try { o(); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
show("bound-target", function(){ var b=function(a,b){ return (this&&this.x)+":"+a+":"+b; }.bind({x:"B"},1); var p=new Proxy(b,{}); var o=new Proxy(p,{}); return o(2); });
show("generator-target", function(){ function* g(a){ yield a+1; } var p=new Proxy(g,{}); var o=new Proxy(p,{}); return o(4).next().value; });
show("class-target", function(){ class C { constructor(x){ this.x=x; } } var p=new Proxy(C,{}); var o=new Proxy(p,{}); try { o(1); } catch(e){ return e.name+"|"+e.message; } });
show("inner-throw", function(){ var p=new Proxy(function(){ throw new RangeError("target"); },{ apply(){ throw new SyntaxError("trap"); } }); var o=new Proxy(p,{}); try { o(); } catch(e){ return e.name+"|"+e.message; } });
show("target-throw", function(){ var p=new Proxy(function(){ throw new RangeError("target"); },{}); var o=new Proxy(p,{}); try { o(); } catch(e){ return e.name+"|"+e.message; } });
var r=Proxy.revocable(function(){},{});
var ro=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked", function(){ return ro(); });
var r2=Proxy.revocable(function(){},{});
var ro2=r2.proxy; r2.revoke();
show("outer-revoked", function(){ return ro2(); });
show("revoke-in-getter", function(){ log=[]; var rr=Proxy.revocable(function(){ return 1; },{}); var h={}; Object.defineProperty(h,"apply",{ get(){ log.push("get"); rr.revoke(); return undefined; } }); var o=new Proxy(rr.proxy,h); try { return o(); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
show("deep", function(){ log=[]; var inner2=new Proxy(function(a){ return a+1; },{ apply(t,th,a){ log.push("a:"+a.length); return Reflect.apply(t,th,a); } }); var top2=inner2; for (let i=0;i<1024;i++) top2=new Proxy(top2,{}); return top2(4)+"|"+log.join(","); });
"#;

const EXPECTED: &str = "\
direct:1:2|ia:undefined:2,t:1:2
thisArg:x:3:4|ia:x:2,t:3:4
spread:5:6|ia:undefined:2,t:5:6
reflect:y:7:8|ia:y:2,t:7:8
two-level:z:9:10|ia:z:2,t:9:10
no-traps:23|plain:q:11
strict-this:number|number
sloppy-this:object|object
apply-getter:g:13:14|get,a:g:2,ia:g:2,t:13:14
apply-getter-undefined:1:2|get,ia:undefined:2,t:1:2
apply-getter-throws:EvalError|getter|
bound-target:B:1:2
generator-target:5
class-target:TypeError|Cannot call a class constructor C without |new|
inner-throw:SyntaxError|trap
target-throw:RangeError|target
inner-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
revoke-in-getter:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|get
deep:5|a:1
";

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_script(shell: &OsStr, native_lib: Option<&std::path::Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run nested call shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn nested_proxy_calls_forward_to_inner_traps_or_callables() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested proxy calls", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_calls_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested proxy calls", &expected);
    assert_success("rust nested proxy calls", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn a_typed_array_proxy_target_behaves_as_natively() {
    let output = run_script(
        OsStr::new(env!("CARGO_BIN_EXE_jsc")),
        None,
        "var p = new Proxy(new Uint8Array(2), {}); p[0] = 300;
         print(p[0], p[1], p[2], Object.keys(p).join());
         try { p.length } catch (e) { print(e.constructor.name, e.message) }",
    );
    assert_success("typed array proxy target", &output);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "44 0 undefined 0,1\nTypeError Receiver should be a typed array view\n"
    );
}
