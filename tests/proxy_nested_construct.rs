// SPDX-License-Identifier: BSD-3-Clause
//! `new` and `Reflect.construct` through nested proxies. An absent outer
//! construct trap forwards to the inner trap or scripted target while
//! preserving newTarget, spread arguments, revocation and inner trap failures.
//! Bound-target construction returns through the forwarded result path.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + f()); } catch (e) { print(label + ":" + e.name + "|" + e.message); } }
var log=[];
function Base(a,b){ this.sum=a+b; }
var inner=new Proxy(Base,{ construct(t,args,nt){ log.push("ic:"+(nt===Outer)+":"+args.length); return Reflect.construct(t,args,nt); } });
var Outer=new Proxy(inner,{});
show("new", function(){ log=[]; var o=new Outer(1,2); return [o.sum,o instanceof Base,o instanceof Outer,log.join(",")].join("|"); });
show("spread", function(){ log=[]; var o=new Outer(...[3,4]); return [o.sum,log.join(",")].join("|"); });
function Alt(x){ this.alt=x; }
show("reflect-newtarget", function(){ log=[]; var o=Reflect.construct(Outer,[5,6],Alt); return [o.sum,o.alt,o instanceof Alt,o instanceof Base,log.join(",")].join("|"); });
var mid=new Proxy(inner,{});
var top=new Proxy(mid,{});
show("two-level", function(){ log=[]; var o=new top(7,8); return [o.sum,o instanceof Base,log.join(",")].join("|"); });
show("bound-newtarget", function(){ var b=Base.bind(null,7); var p=new Proxy(b,{}); var o=new Proxy(p,{}); var r=Reflect.construct(o,[],Alt); return [r.sum,r.alt,r instanceof Alt,r instanceof Base].join("|"); });
show("bound-zero-args", function(){ function F(){ this.ok=1; } var b=F.bind(null); var p=new Proxy(b,{}); var o=new Proxy(p,{}); return new o().ok; });
var r=Proxy.revocable(Base,{});
var ro=new Proxy(r.proxy,{}); r.revoke();
show("inner-revoked", function(){ return new ro(); });
var r2=Proxy.revocable(Base,{});
var ro2=r2.proxy; r2.revoke();
show("outer-revoked", function(){ return new ro2(); });
var midBase=new Proxy(Base,{});
var rr=Proxy.revocable(midBase,{});
var top2=new Proxy(rr.proxy,{}); rr.revoke();
show("middle-revoked", function(){ return new top2(); });
show("trap-throws", function(){ var p=new Proxy(Base,{ construct(){ throw new SyntaxError("trap"); } }); var o=new Proxy(p,{}); try { new o(); } catch(e){ return e.name+"|"+e.message; } });
show("trap-nonobject", function(){ var p=new Proxy(Base,{ construct(){ return 1; } }); var o=new Proxy(p,{}); try { new o(); } catch(e){ return e.name+"|"+e.message; } });
show("trap-object", function(){ var p=new Proxy(Base,{ construct(){ return {made:true}; } }); var o=new Proxy(p,{}); return new o().made; });
show("construct-getter-undefined", function(){ log=[]; var rr2=Proxy.revocable(Base,{}); var h={}; Object.defineProperty(h,"construct",{ get(){ log.push("get"); return undefined; } }); var o=new Proxy(rr2.proxy,h); var x=new o(9,10); return [x.sum,log.join(",")].join("|"); });
show("construct-getter-revokes", function(){ log=[]; var rr3=Proxy.revocable(Base,{}); var h={}; Object.defineProperty(h,"construct",{ get(){ log.push("get"); rr3.revoke(); return undefined; } }); var o=new Proxy(rr3.proxy,h); try { new o(); } catch(e){ return e.name+"|"+e.message+"|"+log.join(","); } });
show("construct-getter-throws", function(){ var h={}; Object.defineProperty(h,"construct",{ get(){ throw new EvalError("getter"); } }); var o=new Proxy(Base,h); try { new o(); } catch(e){ return e.name+"|"+e.message; } });
show("newtarget-proxy", function(){ var p=new Proxy(Base,{ construct(t,a,nt){ log.push("c"); return Reflect.construct(t,a,nt); } }); var o=new Proxy(p,{}); function N(){ this.n=1; } var nt=new Proxy(N,{}); var r=Reflect.construct(o,[11,12],nt); return [r.sum,r.n,r instanceof N,log.join(",")].join("|"); });
show("deep", function(){ log=[]; var deep=new Proxy(Base,{ construct(t,a,nt){ log.push("c"); return Reflect.construct(t,a,nt); } }); var top3=deep; for (let i=0;i<1024;i++) top3=new Proxy(top3,{}); var r=new top3(1,2); return [r.sum,log.join(",")].join("|"); });
"#;

const EXPECTED: &str = "\
new:3|true|true|ic:true:2
spread:7|ic:true:2
reflect-newtarget:11||true|false|ic:false:2
two-level:15|true|ic:false:2
bound-newtarget:NaN||true|false
bound-zero-args:1
inner-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
outer-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
middle-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
trap-throws:SyntaxError|trap
trap-nonobject:TypeError|Result from Proxy handler's 'construct' method should be an object
trap-object:true
construct-getter-undefined:19|get
construct-getter-revokes:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|get
construct-getter-throws:EvalError|getter
newtarget-proxy:23||true|get,c
deep:3|c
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
        .expect("run nested construct shell")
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
fn nested_proxy_constructs_forward_with_new_target() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust nested proxy constructs", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn nested_proxy_constructs_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native nested proxy constructs", &expected);
    assert_success("rust nested proxy constructs", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
