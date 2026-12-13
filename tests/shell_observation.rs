// SPDX-License-Identifier: BSD-3-Clause
use std::process::{Command, Output};

fn run(source: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", source])
        .output()
        .unwrap()
}

const OBSERVATION: &str = r#"
let flat = "abc";
let wide = "\u00e9";
let emoji = "\u{1f600}";
let rope = "x".repeat(40000) + "x".repeat(40000);
print(isRope(flat), isRope(rope), isRope(1), isRope(new String("x")));
print(is8BitString(flat), is8BitString(wide), is8BitString(emoji), is8BitString(rope), is8BitString(1));

let object = {};
print(hasCustomProperties(object));
object.f = 1;
print(hasCustomProperties(object));
let array = [1, 2];
print(hasCustomProperties(array));
array.extra = 1;
print(hasCustomProperties(array));
let view = new Uint8Array(2);
print(hasCustomProperties(view));
view.extra = 1;
print(hasCustomProperties(view));
let text = new String("xy");
print(hasCustomProperties(text));
text.extra = 1;
print(hasCustomProperties(text));
function ordinary() {}
print(hasCustomProperties(ordinary));
ordinary.extra = 1;
print(hasCustomProperties(ordinary));
let pattern = /x/;
print(hasCustomProperties(pattern));
pattern.lastIndex = 2;
print(hasCustomProperties(pattern));
pattern.extra = 1;
print(hasCustomProperties(pattern));
print(hasCustomProperties(new Map()), hasCustomProperties(new Set()));
print(hasCustomProperties(new Date(0)), hasCustomProperties(Promise.resolve(1)));
print(hasCustomProperties(Object(Symbol("s"))), hasCustomProperties(Object(2n)));
print(hasCustomProperties(new Error("x")));
print(hasCustomProperties(1), hasCustomProperties(null));
let trapCalls = 0;
let proxy = new Proxy({ a: 1 }, { ownKeys() { trapCalls++; throw new Error("trap"); } });
print(hasCustomProperties(proxy), trapCalls);
(function () {
    let args = arguments;
    print(hasCustomProperties(args));
    args.extra = 1;
    print(hasCustomProperties(args));
})(1, 2);

print(isHeapBigInt(1n), isHeapBigInt(1), isHeapBigInt("1"),
      isHeapBigInt(Symbol("s")), isHeapBigInt({}));
let heapBigInt = createHeapBigInt("42");
print(typeof heapBigInt, heapBigInt === 42n,
      createHeapBigInt(5n) === 5n, createHeapBigInt(true) === 1n);
try { createHeapBigInt(1); } catch (error) { print(error.name, error.message); }
try { createHeapBigInt(null); } catch (error) { print(error.name); }
try { createHeapBigInt(Symbol("s")); } catch (error) { print(error.name); }

print(gcHeapSize());
let keep = { x: 1 };
print(gcHeapSize());
let collected = gc();
print(gcHeapSize() === collected, collected > 0);
let full = fullGC();
print(gcHeapSize() === full, full > 0);
let eden = edenGC();
print(gcHeapSize() === eden, eden > 0);
print(keep.x);

let origin = callerSourceOrigin();
print(typeof origin, origin.length > 0);
print(origin === callerSourceOrigin());
print([0].map(callerSourceOrigin)[0] === origin);
print(eval("callerSourceOrigin()") === origin);
print((new Function("return callerSourceOrigin()"))() === origin);

setRandomSeed(153895);
print(getRandomSeed());
print(Math.random());
print(Math.random());
setRandomSeed(-1);
print(getRandomSeed());
setRandomSeed();
print(getRandomSeed());
setRandomSeed(0);
print(getRandomSeed());
"#;

const OBSERVATION_EXPECTED: &str = "\
false true false false
true true false true false
false
true
false
true
false
true
false
true
false
true
false
false
true
false false
false false
false false
true
false false
false 0
false
true
true false false false false
bigint true true true
TypeError Invalid argument type in ToBigInt operation
TypeError
TypeError
0
0
true true
true true
true true
1
string true
true
true
true
true
153895
0.00014332513352899312
0.30483089121446616
4294967295
0
0
";

#[test]
fn shell_observation_builtins_report_bounded_state() {
    let out = run(OBSERVATION);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), OBSERVATION_EXPECTED);
}

#[test]
fn observation_builtins_respect_shadowing() {
    let out = run(
        "let isRope=()=>1, is8BitString=()=>2, hasCustomProperties=()=>3,
             gcHeapSize=()=>4, getRandomSeed=()=>5, setRandomSeed=()=>6;
         print(isRope(), is8BitString(), hasCustomProperties(), gcHeapSize(),
               getRandomSeed(), setRandomSeed());",
    );
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"1 2 3 4 5 6\n");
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

// The probe avoids representation choices where the two engines legitimately
// differ: this engine keeps a large `repeat` result as a rope while the pinned
// shell flattens it, so `isRope` is compared only for a flat string and a rope
// built by concatenation. `callerSourceOrigin` is covered by the pinned stress
// case below; this engine returns the recorded source string where the shell
// renders a file URL, so exact output is intentionally not compared here.
const DIFFERENTIAL: &str = r#"
function report(name, value) { print(name + ":" + value); }
report("isRope-flat", isRope("abc"));
report("isRope-concat", isRope("x".repeat(40000) + "x".repeat(40000)));
report("isRope-nonstring", isRope(1));
report("is8-ascii", is8BitString("abc"));
report("is8-latin1", is8BitString("\u00e9"));
report("is8-wide", is8BitString("\u{1f600}"));
report("is8-nonstring", is8BitString(1));
report("custom-empty", hasCustomProperties({}));
let object = {};
object.f = 1;
report("custom-object", hasCustomProperties(object));
report("custom-array", hasCustomProperties([1, 2]));
let array = [1, 2];
array.extra = 1;
report("custom-array-prop", hasCustomProperties(array));
report("custom-view", hasCustomProperties(new Uint8Array(2)));
let view = new Uint8Array(2);
view.extra = 1;
report("custom-view-prop", hasCustomProperties(view));
report("custom-string", hasCustomProperties(new String("xy")));
report("custom-regexp", hasCustomProperties(/x/));
report("custom-map", hasCustomProperties(new Map()));
report("custom-set", hasCustomProperties(new Set()));
report("custom-date", hasCustomProperties(new Date(0)));
report("custom-error", hasCustomProperties(new Error("x")));
report("custom-primitive", hasCustomProperties(1));
report("custom-proxy", hasCustomProperties(new Proxy({}, { ownKeys() { throw new Error("trap"); } })));
report("heap-fresh", gcHeapSize());
gc();
report("heap-after-gc", gcHeapSize() > 0);
report("isHeapBigInt", isHeapBigInt(1n) + "," + isHeapBigInt(1) + "," + isHeapBigInt("1"));
report("createHeapBigInt", createHeapBigInt("42"));
setRandomSeed(153895);
report("seed", getRandomSeed());
report("random", Math.random());
setRandomSeed(-1);
report("seed-wrap", getRandomSeed());
"#;

#[test]
#[ignore = "requires NATIVE_JSC or WEBKIT_RELEASE"]
fn shell_observation_matches_native() {
    let native = Command::new(native_shell())
        .args(["-e", DIFFERENTIAL])
        .output()
        .unwrap();
    assert!(
        native.status.success() && native.stderr.is_empty(),
        "{native:?}"
    );
    let ours = run(DIFFERENTIAL);
    assert!(
        ours.status.success() && ours.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&ours.stderr)
    );
    assert_eq!(ours.stdout, native.stdout);
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and NATIVE_JSC or WEBKIT_RELEASE"]
fn pinned_source_origin_stress_passes() {
    let source =
        std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE to the WebKit checkout");
    let script = std::path::PathBuf::from(source)
        .join("JSTests")
        .join("stress")
        .join("source-origin.js");
    let native = Command::new(native_shell()).arg(&script).output().unwrap();
    assert!(
        native.status.success() && native.stderr.is_empty(),
        "{native:?}"
    );
    let ours = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        ours.status.success() && ours.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&ours.stderr)
    );
}
