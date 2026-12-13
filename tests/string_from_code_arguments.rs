// SPDX-License-Identifier: BSD-3-Clause
//! `String.fromCharCode` and `String.fromCodePoint` argument semantics.
//! Every argument is converted with ToNumber in order, a missing second
//! argument stays absent, the receiver is ignored, and fromCodePoint checks
//! each converted value before converting the next one.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";
const UPSTREAM: &[&str] = &[
    "string-from-char-code-change-structure.js",
    "string-from-char-code-change-structure-not-dead.js",
    "string-from-char-code-multiple-int32-arguments.js",
    "string-from-code-point.js",
    "string-from-code-point-intrinsic.js",
];

const SCRIPT: &str = r#"
function show(n,f){ try { print(n+':'+JSON.stringify(f())); } catch(e){ print(n+':'+e.name+'|'+e.message); } }
var calls=0;
show('direct-object', function(){ calls=0; var s=String.fromCharCode({valueOf(){calls++; return 65;}}); return s+','+calls; });
show('direct-multi', function(){ calls=0; var s=String.fromCharCode(0x41,{valueOf(){calls++; return 0x42;}},0x43); return s+','+calls; });
show('fcc-none', function(){ return String.fromCharCode(); });
show('fcc-one', function(){ return String.fromCharCode(65); });
show('fcc-two-undefined', function(){ return String.fromCharCode(65, undefined); });
show('fcc-receiver', function(){ return String.fromCharCode.call({x:1}, 66); });
show('fcc-noargs-receiver', function(){ return String.fromCharCode.call(65); });
show('fcp-none', function(){ return String.fromCodePoint(); });
show('fcp-one', function(){ return String.fromCodePoint(65); });
show('fcp-two-undefined', function(){ return String.fromCodePoint(65, undefined); });
show('fcp-receiver', function(){ return String.fromCodePoint.call({x:1}, 66); });
show('fcp-noargs-receiver', function(){ return String.fromCodePoint.call(65); });
show('fcc-first-none', function(){ var f=String.fromCharCode; return f(); });
show('fcc-first-one', function(){ var f=String.fromCharCode; return f(65); });
show('fcc-first-two', function(){ var f=String.fromCharCode; return f(65, 66); });
show('fcp-first-none', function(){ var f=String.fromCodePoint; return f(); });
show('fcp-first-one', function(){ var f=String.fromCodePoint; return f(65); });
show('fcp-first-bad', function(){ var f=String.fromCodePoint; return f(65, -1); });
show('fcc-symbol', function(){ return String.fromCharCode(Symbol.iterator); });
show('fcp-symbol', function(){ return String.fromCodePoint(Symbol.iterator); });
show('fcp-order', function(){ var log=[]; try { String.fromCodePoint({valueOf(){log.push('a'); return 65;}}, {valueOf(){log.push('b'); return -1;}}, {valueOf(){log.push('c'); return 66;}}); } catch(e){ return e.name+'|'+log.join(','); } });
show('fcc-shadow', function(){ var old=String.fromCharCode; String.fromCharCode=function(){ return 'X'; }; try { return String.fromCharCode(65); } finally { String.fromCharCode=old; } });
show('fcp-shadow', function(){ var old=String.fromCodePoint; String.fromCodePoint=function(){ return 'Y'; }; try { return String.fromCodePoint(65); } finally { String.fromCodePoint=old; } });
"#;

const EXPECTED: &str = "\
direct-object:\"A,1\"
direct-multi:\"ABC,1\"
fcc-none:\"\"
fcc-one:\"A\"
fcc-two-undefined:\"A\\u0000\"
fcc-receiver:\"B\"
fcc-noargs-receiver:\"\"
fcp-none:\"\"
fcp-one:\"A\"
fcp-two-undefined:RangeError|Arguments contain a value that is out of range of code points
fcp-receiver:\"B\"
fcp-noargs-receiver:\"\"
fcc-first-none:\"\"
fcc-first-one:\"A\"
fcc-first-two:\"AB\"
fcp-first-none:\"\"
fcp-first-one:\"A\"
fcp-first-bad:RangeError|Arguments contain a value that is out of range of code points
fcc-symbol:TypeError|Cannot convert a symbol to a number
fcp-symbol:TypeError|Cannot convert a symbol to a number
fcp-order:\"RangeError|a,b\"
fcc-shadow:\"X\"
fcp-shadow:\"Y\"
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

fn run(
    shell: &OsStr,
    native_lib: Option<&std::path::Path>,
    budget: Option<&str>,
    source: &str,
) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    if let Some(budget) = budget {
        command.args(["--max-instructions", budget]);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run string-from-code shell")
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
fn string_from_code_arguments_match_the_spec() {
    let output = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, None, SCRIPT);
    assert_success("rust string from code", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn string_from_code_arguments_match_native() {
    let (native, lib) = native_shell();
    let expected = run(&native, Some(&lib), None, SCRIPT);
    let actual = run(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, None, SCRIPT);
    assert_success("native string from code", &expected);
    assert_success("rust string from code", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_string_from_code_scripts_match_native() {
    let source_root = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    let (native, lib) = native_shell();
    for name in UPSTREAM {
        let path = source_root.join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let text = std::fs::read_to_string(&path).expect("read pinned string test");
        // The pinned scripts warm up through the shell's testLoopCount. Keep
        // the loop bounded here and compare both shells directly.
        let source = format!("var testLoopCount = 32;\n{text}");
        let expected = run(&native, Some(&lib), None, &source);
        let actual = run(
            OsStr::new(env!("CARGO_BIN_EXE_jsc")),
            None,
            Some("200000000"),
            &source,
        );
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
