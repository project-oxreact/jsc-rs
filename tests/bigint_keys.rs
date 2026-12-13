// SPDX-License-Identifier: BSD-3-Clause
//! BigInt keys in `Map`, `Set`, upsert, iteration, set algebra and `groupBy`.
//! The scripts compare value-equal BigInts made by separate expressions, and
//! keep them distinct from number and string keys.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function state(array) {
    let result = 'len=' + array.length + '[';
    for (let index = 0; index < array.length; index++) {
        result += (index in array) ? String(array[index]) : 'H';
        result += ',';
    }
    return result + ']';
}
function mapState(map) {
    let result = [];
    for (let entry of map)
        result.push(String(entry[0]) + '=' + String(entry[1]));
    return result.join(';');
}
function setState(set) {
    let result = [];
    for (let value of set)
        result.push(String(value));
    return result.join(',');
}

print('lit:' + String(1n) + ',' + String(1n + 0n) + ',' + String(BigInt(1)) +
      ',' + String(BigInt('1')));
var map = new Map([[1n, 'big'], [1, 'num'], ['1', 'str']]);
print('distinct:' + map.size + '|' + map.get(1n) + '|' + map.get(1) + '|' +
      map.get('1'));
print('equal-get:' + map.get(1n + 0n) + '|' + map.get(BigInt(1)));
print('has:' + map.has(1n + 0n) + '|' + map.has(1) + '|' + map.has('1'));
map.set(1n + 0n, 'updated');
print('update:' + map.size + '|' + map.get(1n) + '|' + mapState(map));
map.set(2n, 'two');
print('order:' + mapState(map));
print('del:' + map.delete(BigInt(2)) + '|' + map.delete(2n) + '|' + map.size);
map.set(2n, 'again');
print('readd:' + mapState(map));
var set = new Set([1n, 1n + 0n, BigInt(1), 1, '1', 2n]);
print('set:' + set.size + '|' + setState(set));
print('sethas:' + set.has(1n + 0n) + '|' + set.has(1) + '|' + set.has('1'));
print('setdel:' + set.delete(BigInt(1)) + '|' + set.size + '|' + setState(set));

var upsert = new Map();
print('upsert1:' + upsert.getOrInsert(1n, 'one'));
print('upsert2:' + upsert.getOrInsert(1n + 0n, 'other'));
print('upsert3:' + upsert.getOrInsert(1, 'num'));
print('upsert4:' + upsert.getOrInsert('1', 'str'));
print('upsert5:' + upsert.getOrInsert(BigInt(2), 'two'));
print('upsert:' + upsert.size + '|' + mapState(upsert));
var computed = new Map();
print('computed1:' + computed.getOrInsertComputed(1n, function (key) {
    return String(key) + ':first';
}));
print('computed2:' + computed.getOrInsertComputed(1n + 0n, function () {
    return 'bad';
}));
print('computed3:' + computed.getOrInsertComputed(1, function () {
    return 'num';
}));
print('computed4:' + computed.getOrInsertComputed('1', function () {
    return 'str';
}));
print('computed:' + computed.size + '|' + mapState(computed));

var a = new Set([1n, 2n, 3n, 1, 2, '1']);
var b = new Set([2n, 3n, 4n, 2, 3]);
print('union:' + setState(a.union(b)) + '|size=' + a.union(b).size);
print('inter:' + setState(a.intersection(b)));
print('diff:' + setState(a.difference(b)));
print('sym:' + setState(a.symmetricDifference(b)));
print('sub:' + a.isSubsetOf(b) + '|' + new Set([2n, 3n]).isSubsetOf(b));
print('super:' + a.isSupersetOf(new Set([2n, 3n, 2])) + '|' +
      a.isSupersetOf(new Set([2n, 3n, 9])));
print('disjoint:' + a.isDisjointFrom(new Set([4n, 5n])) + '|' +
      a.isDisjointFrom(new Set([2n, 9])));

var grouped = Map.groupBy([1, 2, 3, 4, 5], function (x) {
    return x === 1 ? 1n : x === 2 ? BigInt(1) : x === 3 ? 1 : x === 4 ? '1' : 2n;
});
print('groupby:' + grouped.size + '|' + mapState(grouped));
var objectGroups = Object.groupBy([1, 2, 3, 4, 5], function (x) {
    return x === 1 ? 1n : x === 2 ? BigInt(1) : x === 3 ? 1 : x === 4 ? '1' : 2n;
});
print('objectgroup:' + Object.keys(objectGroups).join(',') + '|' +
      state(objectGroups['1']) + '|' + state(objectGroups['1']) + '|' +
      state(objectGroups['2']));

var large = 123456789012345678901234567890n;
var largeMap = new Map([[large, 'x'], [123456789012345678901234567891n, 'y']]);
print('large:' + largeMap.size + '|' + largeMap.get(large + 0n) + '|' +
      largeMap.has(-large));
var zero = new Map([[0n, 'z'], [0, 'n'], [-0, 'm']]);
print('zero:' + zero.size + '|' + zero.get(0n) + '|' + zero.get(0));
print('neg:' + new Set([-1n, -1n, 1n]).size);
"#;

const EXPECTED: &[&str] = &[
    "lit:1,1,1,1",
    "distinct:3|big|num|str",
    "equal-get:big|big",
    "has:true|true|true",
    "update:3|updated|1=updated;1=num;1=str",
    "order:1=updated;1=num;1=str;2=two",
    "del:true|false|3",
    "readd:1=updated;1=num;1=str;2=again",
    "set:4|1,1,1,2",
    "sethas:true|true|true",
    "setdel:true|3|1,1,2",
    "upsert1:one",
    "upsert2:one",
    "upsert3:num",
    "upsert4:str",
    "upsert5:two",
    "upsert:4|1=one;1=num;1=str;2=two",
    "computed1:1:first",
    "computed2:1:first",
    "computed3:num",
    "computed4:str",
    "computed:3|1=1:first;1=num;1=str",
    "union:1,2,3,1,2,1,4,3|size=8",
    "inter:2,3,2",
    "diff:1,1,1",
    "sym:1,1,1,4,3",
    "sub:false|true",
    "super:true|false",
    "disjoint:true|false",
    "groupby:4|1=1,2;1=3;1=4;2=5",
    "objectgroup:1,2|len=4[1,2,3,4,]|len=4[1,2,3,4,]|len=1[5,]",
    "large:2|x|false",
    "zero:2|z|m",
    "neg:2",
];

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run BigInt key shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run BigInt key file")
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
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
fn bigint_keys_cover_map_set_upsert_iteration_algebra_and_group_by() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint_keys_match_native() {
    let (native, lib) = native_shell();
    let native_output = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &native_output);
    assert_success("rust", &actual);
    let native_text = String::from_utf8_lossy(&native_output.stdout);
    assert_eq!(native_text.lines().collect::<Vec<_>>(), EXPECTED);
    assert_eq!(actual.stdout, native_output.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_bigint_map_set_script_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let path = root.join("JSTests/stress/bigint32-map-set.js");
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_success("native bigint32-map-set.js", &expected);
    assert_success("rust bigint32-map-set.js", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
