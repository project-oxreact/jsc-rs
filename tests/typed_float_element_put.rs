// SPDX-License-Identifier: BSD-3-Clause

//! Element stores to float typed arrays convert object values with the same
//! observable ToNumber order as the pinned shell. Named properties stay
//! objects, and invalid indices still run the value conversion before the
//! store becomes a no-op.

use jsc_rs::bytecode::instructions;
use jsc_rs::compiler::compile;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function show(n,f){try{print(n+':'+f())}catch(e){print(n+':'+e.name+'|'+e.message)}}
var object={valueOf(){return 2.25}};
var values=[0,1,-1,300,1.5,-0,NaN,Infinity,-Infinity,1e40,-1e-50,1e-40,0.1,0x7fffffff,-0x80000000,"3.5",object,undefined,null,true];
show('all',function(){var lines=[]; for(const c of [Float16Array,Float32Array,Float64Array]){var out=[]; for(const v of values){var a=new c(4);a[2]=v;var got=a[2];var want=c.of(v)[0];out.push(Object.is(got,want)?'1':'0');} lines.push(c.name+':'+out.join(''));} return lines.join('|');});
show('bits',function(){var bits=new Uint32Array([0x7fc00001,0xff800000,0x00000001,0x3fc00000,0xbe800000]);var view=new Float32Array(bits.buffer);var out=[];for(var i=0;i<5;i++){var x=view[i];out.push(Object.is(x,NaN)?'nan':String(x));}return out.join(',');});
show('oob',function(){var a=new Float32Array(2);var log=[];var v={valueOf(){log.push('v');return 1.5}};a[5]=v;return [a[5],log.join(',')].join('|');});
show('bad-index',function(){var a=new Float32Array(2);var log=[];var v={valueOf(){log.push('v');return 1.5}};a[-1]=v;return [a[-1],log.join(',')].join('|');});
show('named',function(){var a=new Float32Array(2);var o={};a.foo=o;return a.foo===o;});
show('order',function(){var a=new Float64Array(4);var log=[];var k={toString(){log.push('k');return '2'}};var v={valueOf(){log.push('v');return 1.5}};a[k]=v;return [log.join(','),a[2]].join('|');});
show('single-eval',function(){var a=new Float64Array(2);var log=[];function target(){log.push('t');return a}function key(){log.push('k');return '0'}function rhs(){log.push('r');return {valueOf(){log.push('c');return 1.5}}}target()[key()]=rhs();return [log.join(','),a[0]].join('|');});
show('strict-oob',function(){'use strict';var a=new Float64Array(1);var n=0;a[5]={valueOf(){n++;return 1}};return [a[5],n].join(',');});
show('symbol',function(){var a=new Float64Array(1);var v={[Symbol.toPrimitive](h){return h==='number'?3.5:9}};a[0]=v;return a[0];});
show('throw-valueof',function(){var a=new Float64Array(1);a[0]={valueOf(){throw new RangeError('v')}};return a[0];});
show('throw-tostring',function(){var a=new Float64Array(1);a[0]={valueOf(){return {}},toString(){throw new RangeError('s')}};return a[0];});
show('oob-read',function(){var a=new Float64Array(2);a[0]=1;return [a[0],a[2],a[-1]].join(',');});"#;

const EXPECTED: &[&str] = &[
    "all:Float16Array:11111111111111111111|Float32Array:11111111111111111111|Float64Array:11111111111111111111",
    "bits:nan,-Infinity,1.401298464324817e-45,1.5,-0.25",
    "oob:|v",
    "bad-index:|v",
    "named:true",
    "order:k,v|1.5",
    "single-eval:t,k,r,c|1.5",
    "strict-oob:,1",
    "symbol:3.5",
    "throw-valueof:RangeError|v",
    "throw-tostring:RangeError|s",
    "oob-read:1,,",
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
        .expect("run typed float store shell")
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
fn ordinary_property_assignment_keeps_its_bytecode_shape() {
    let source = "var o = {}; o[0] = 1;";
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let ops = instructions(&code.bytecode().bytes)
        .map(|inst| inst.unwrap().opcode().name)
        .collect::<Vec<_>>();
    assert!(!ops.contains(&"op_call"), "{ops:?}");
    assert!(ops.contains(&"op_put_by_val"), "{ops:?}");
}

#[test]
fn float_element_stores_convert_object_values() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn float_element_stores_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_llint_float_typed_array_get_put_by_val_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/llint-float-typed-array-get-put-by-val.js");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned float test {}: {error}", path.display()));
    let script = format!("var testLoopCount=200;\n{source}");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &script);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &script);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
