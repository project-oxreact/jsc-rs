// SPDX-License-Identifier: BSD-3-Clause

//! Shell `$.createRealm` and `$.globalObjectFor`: new realms return the dollar
//! object of their own global, and objects resolve to the global that owns
//! them. Covers descriptors, errors, bound and proxy ownership, realms, and the
//! pinned dollar-global-object program.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
show('global-desc',function(){var d=Object.getOwnPropertyDescriptor($,'global');return [d.writable,d.enumerable,d.configurable,d.value===globalThis].join('|')});
show('type',function(){return [typeof $.createRealm,$.createRealm.length,$.createRealm.name,typeof $.globalObjectFor,$.globalObjectFor.length,$.globalObjectFor.name].join('|')});
show('desc-create',function(){var d=Object.getOwnPropertyDescriptor($,'createRealm');return [d.writable,d.enumerable,d.configurable,typeof d.value].join('|')});
show('desc-gof',function(){var d=Object.getOwnPropertyDescriptor($,'globalObjectFor');return [d.writable,d.enumerable,d.configurable,typeof d.value].join('|')});
show('create-return',function(){var r=$.createRealm();return [typeof r,Object.prototype.toString.call(r),r===$,r.global===globalThis,typeof r.global,typeof r.detachArrayBuffer,typeof r.createRealm,typeof r.globalObjectFor,typeof r.gc,typeof r.clearKeptObjects].join('|')});
show('create-distinct',function(){var a=$.createRealm(),b=$.createRealm();return [a===b,a.global===b.global,a.global===globalThis,a!==a.global].join('|')});
show('create-extra',function(){var r=$.createRealm(1,2,3);return [typeof r,typeof r.global].join('|')});
show('create-receiver',function(){var r=$.createRealm.call({});return [typeof r,typeof r.global].join('|')});
show('gof-current',function(){return [$.globalObjectFor(globalThis)===globalThis,$.globalObjectFor($)===globalThis,$.globalObjectFor({})===globalThis,$.globalObjectFor([])===globalThis,$.globalObjectFor(function(){})===globalThis].join('|')});
show('gof-primitive',function(){return [$.globalObjectFor('x'),$.globalObjectFor(1),$.globalObjectFor(null),$.globalObjectFor(undefined),$.globalObjectFor(true),$.globalObjectFor(Symbol('s'))].join('|')});
show('gof-missing',function(){try{$.globalObjectFor()}catch(e){return e.name+'|'+e.message}return 'no'});
show('gof-extra',function(){var r=$.createRealm();return $.globalObjectFor(r.global,1,2)===r.global});
show('gof-receiver',function(){var r=$.createRealm();return [r.globalObjectFor.call({},r.global)===r.global,$.globalObjectFor.apply(null,[globalThis])===globalThis,$.globalObjectFor.bind({})(globalThis)===globalThis].join('|')});
show('gof-new-realm',function(){var r=$.createRealm();var o=new r.global.Object();var a=new r.global.Array();var f=new r.global.Function('return 1');return [$.globalObjectFor(o)===r.global,$.globalObjectFor(a)===r.global,$.globalObjectFor(f)===r.global,r.globalObjectFor(o)===r.global].join('|')});
show('gof-nullproto',function(){var r=$.createRealm();var o=r.global.Object.create(null);return [$.globalObjectFor(o)===r.global,r.globalObjectFor(o)===r.global].join('|')});
show('gof-cross-fn',function(){var r=$.createRealm();var f=r.global.Function('return this');return [f()===r.global,$.globalObjectFor(f)===r.global].join('|')});
show('gof-bound',function(){var r=$.createRealm();var f=r.global.Function('return this').bind({});return $.globalObjectFor(f)===r.global});
show('gof-proxy',function(){var r=$.createRealm();var o=new r.global.Proxy({},{});return $.globalObjectFor(o)===r.global});
show('gof-this',function(){var r=$.createRealm();return [r.globalObjectFor(r)===r.global,r.globalObjectFor(r.global)===r.global].join('|')});
show('create-isolation',function(){var r=$.createRealm();return [typeof r.global.detachArrayBuffer,typeof r.global.transferArrayBuffer,typeof r.global.gc,typeof r.global.releaseWeakRefs].join('|')});
show('create-detach',function(){var r=$.createRealm();var b=new r.global.ArrayBuffer(2);var a=new r.global.Uint8Array(b);r.detachArrayBuffer(b);return [b.byteLength,a.length].join('|')});
show('new-create',function(){try{return new $.createRealm()}catch(e){return e.name+'|'+e.message}});
show('new-gof',function(){try{return new $.globalObjectFor({})}catch(e){return e.name+'|'+e.message}});
show('preserved',function(){return [typeof releaseWeakRefs,releaseWeakRefs.length,typeof $.clearKeptObjects,typeof $.gc,typeof $.detachArrayBuffer].join('|')});"#;

const EXPECTED: &[&str] = &[
    "global-desc:true|true|true|true",
    "type:function|0|createRealm|function|1|globalObjectFor",
    "desc-create:true|true|true|function",
    "desc-gof:true|true|true|function",
    "create-return:object|[object Object]|false|false|object|function|function|function|function|function",
    "create-distinct:false|false|false|true",
    "create-extra:object|object",
    "create-receiver:object|object",
    "gof-current:true|true|true|true|true",
    "gof-primitive:|||||",
    "gof-missing:Error|Not enough arguments",
    "gof-extra:true",
    "gof-receiver:true|true|true",
    "gof-new-realm:true|true|true|true",
    "gof-nullproto:true|true",
    "gof-cross-fn:true|true",
    "gof-bound:true",
    "gof-proxy:true",
    "gof-this:true|true",
    "create-isolation:undefined|function|function|function",
    "create-detach:0|0",
    "new-create:TypeError|function is not a constructor (evaluating 'new $.createRealm()')",
    "new-gof:TypeError|function is not a constructor (evaluating 'new $.globalObjectFor({})')",
    "preserved:function|0|function|function|function",
];

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run dollar realm shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

#[test]
fn dollar_realm_methods_match_the_shell() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn dollar_realm_methods_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_dollar_global_object_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/dollar-global-object.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned {}: {error}", path.display()));
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
