// SPDX-License-Identifier: BSD-3-Clause
//! `Object.keys`, `values`, `entries`, `assign`, the integrity functions,
//! `hasOwn`, `is`, `getPrototypeOf` and `setPrototypeOf` through the shell.
//!
//! The scripts run through the real compiler and interpreter. The ignored test
//! compares every printed line with the native shell:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test object_builtins -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` is unset or wrong, and kills a shell that
//! outlives its timeout.

use jsc_rs::compiler::{RuntimeValue, compile};
use jsc_rs::interpreter::Error;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Helpers shared by the scripts. Functions are not values in this engine, so
/// each probe is its own function instead of a callback.
const PRELUDE: &str = r#"
function show(a){var s='['; for(var i=0;i<a.length;i++){ s=s+a[i]+(i+1<a.length?',':'') } return s+']'}
function err(e){ return e.name+': '+e.message }
function keysOf(x){ try { return show(Object.keys(x)) } catch(e){ return err(e) } }
function valuesOf(x){ try { return show(Object.values(x)) } catch(e){ return err(e) } }
function entriesOf(x){ try { var r=Object.entries(x), s=''; for(var i=0;i<r.length;i++){ s=s+show(r[i]) } return r.length+':'+s } catch(e){ return err(e) } }
function hasOwn(x,k){ try { return Object.hasOwn(x,k) } catch(e){ return err(e) } }
function freezeOf(x){ try { return Object.freeze(x)===x } catch(e){ return err(e) } }
function sloppyWrites(o){ o.x=9; o.fresh=1; var d=delete o.x; return d+' '+o.x+' '+o.fresh }
function strictSet(o,k){ 'use strict'; try { o[k]=7; return 'ok' } catch(e){ return err(e) } }
function strictDelete(o,k){ 'use strict'; try { return delete o[k] } catch(e){ return err(e) } }
function strictLength(o,n){ 'use strict'; try { o.length=n; return 'ok' } catch(e){ return err(e) } }
function setProto(o,p){ try { return Object.setPrototypeOf(o,p)===o } catch(e){ return err(e) } }
"#;

const ENUMERATION: &str = r#"
var o={b:1,a:2,3:'x',1:'y'};
print(keysOf(o), valuesOf(o), entriesOf(o));
print(keysOf([5,,7]), valuesOf([5,,7]), entriesOf([5,,7]));
var arr=[1,2]; arr.extra=3; print(keysOf(arr), arr.length);
print(keysOf('ab'), valuesOf('ab'), entriesOf('ab'), keysOf(''), keysOf(5), valuesOf(true), entriesOf(5));
print(keysOf(null), '|', keysOf(undefined), '|', keysOf());
print(valuesOf(null), '|', valuesOf(undefined), '|', entriesOf(null), '|', entriesOf());
var hidden={a:1}; var inherited=Object.setPrototypeOf({own:1}, {up:2});
print(keysOf(inherited), valuesOf(inherited), entriesOf(inherited));
var p=Object.keys({k:1}); p[0]='changed'; print(p.length, p[0], Object.keys({k:1})[0]);
var e=Object.entries({k:'v'}); e[0][1]='w'; print(e[0][0], e[0][1], Object.values({k:'v'})[0]);
print(typeof Object.keys({}), Object.keys({}).length, Object.entries([]).length);
print(hasOwn({a:1},'a'), hasOwn({a:1},'b'), hasOwn([1],0), hasOwn([1],'0'), hasOwn([1],'length'), hasOwn([1],1));
print(hasOwn('abc',1), hasOwn('abc',3), hasOwn('abc','length'), hasOwn(5,'x'), hasOwn(true,'x'), hasOwn({1:1},1));
print(hasOwn(null,'x'), '|', hasOwn(undefined,'x'), '|', hasOwn({a:1}), hasOwn({undefined:1}));
print(hasOwn(inherited,'own'), hasOwn(inherited,'up'));
"#;

const ASSIGN: &str = r#"
function assignOf(t,s){ try { return show(Object.keys(Object.assign(t,s))) } catch(e){ return err(e) } }
var t={z:0};
print(Object.assign(t,{a:1},null,undefined,5,true)===t, assignOf({}, {x:1,y:2}), assignOf({}, 'xy'), assignOf({}, [7,8]));
print(assignOf(null,{}), '|', assignOf(undefined,{}), '|', Object.assign({q:1}).q);
var order={}; Object.assign(order,{b:1,a:2},{a:3,c:4}); print(show(Object.keys(order)), order.a);
var frozen=Object.freeze({x:1}); print(assignOf(frozen,{x:2}), assignOf(frozen,{y:2}), frozen.x, frozen.y);
var noext=Object.preventExtensions({}); print(assignOf(noext,{q:1}), assignOf(noext,{}), assignOf(noext,5));
var half=Object.preventExtensions({a:0}); print(assignOf(half,{a:1,b:2,c:3}), half.a, half.b);
var sealed=Object.seal({a:1}); print(assignOf(sealed,{a:5}), sealed.a, assignOf(sealed,{b:5}), sealed.b);
var fa=Object.freeze([1,2]); print(assignOf(fa,[9]), fa[0], assignOf(fa,{length:0}), fa.length);
var big=[]; print(assignOf(big,{length:3}), big.length);
var lens=[1,2,3]; Object.assign(lens,{length:1}); print(lens.length, lens[1]);
var src={a:1}; var self=Object.assign(src,src); print(self===src, src.a);
"#;

const INTEGRITY: &str = r#"
var o={a:1,b:2};
print(Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o));
print(Object.preventExtensions(o)===o, Object.isExtensible(o), Object.isSealed(o), Object.isFrozen(o));
print(Object.seal(o)===o, Object.isSealed(o), Object.isFrozen(o));
print(Object.freeze(o)===o, Object.isSealed(o), Object.isFrozen(o), Object.isExtensible(o));
print(Object.isFrozen({}), Object.isFrozen(Object.preventExtensions({})), Object.isSealed(Object.preventExtensions({})), Object.isFrozen(Object.preventExtensions({a:1})));
print(Object.isFrozen([]), Object.isFrozen(Object.freeze([])), Object.isFrozen(Object.seal([1])), Object.isFrozen(Object.freeze([1,2])));
print(Object.freeze(5), Object.freeze('s'), Object.freeze(null), Object.freeze(), Object.freeze(true));
print(Object.seal(5), Object.seal(undefined), Object.preventExtensions(5), Object.preventExtensions(null));
print(Object.isFrozen(5), Object.isFrozen('a'), Object.isFrozen(null), Object.isFrozen(), Object.isSealed(0), Object.isSealed(undefined));
print(Object.isExtensible(5), Object.isExtensible('a'), Object.isExtensible(null), Object.isExtensible(), Object.isExtensible({}));
print(freezeOf({}), freezeOf(7), freezeOf(null));
var again=Object.freeze({n:1}); print(Object.freeze(again)===again, Object.isFrozen(again));
var nested=Object.freeze({inner:{v:1}}); nested.inner.v=2; print(nested.inner.v, Object.isFrozen(nested.inner));
"#;

const WRITES: &str = r#"
var f=Object.freeze({x:1});
print('sloppy frozen', sloppyWrites(f), f.x, f.fresh);
print('strict frozen', strictSet(f,'x'), '|', strictSet(f,'y'), '|', strictDelete(f,'x'), '|', strictDelete(f,'nope'));
var s=Object.seal({x:1});
print('sloppy sealed', sloppyWrites(s), s.x, s.fresh);
print('strict sealed', strictSet(s,'x'), '|', strictSet(s,'y'), '|', strictDelete(s,'x'));
var n=Object.preventExtensions({x:1});
print('sloppy noext', sloppyWrites(n), n.x, n.fresh);
print('strict noext', strictSet(n,'x'), '|', strictSet(n,'y'), '|', strictDelete(n,'x'));
var fa=Object.freeze([1,2]);
fa[0]=9; fa[5]=1; fa.length=0; print('sloppy frozen array', fa.length, fa[0], fa[5], delete fa[0], fa.length);
print('strict frozen array', strictSet(fa,0), '|', strictSet(fa,5), '|', strictLength(fa,0), '|', strictDelete(fa,0), '|', strictDelete(fa,'length'));
var sa=Object.seal([1,2]);
sa[0]=9; sa[4]=1; sa.length=0; print('sloppy sealed array', sa.length, sa[0], sa[4], delete sa[1], sa.length);
print('strict sealed array', strictSet(sa,0), '|', strictSet(sa,4), '|', strictLength(sa,0), '|', strictLength(sa,2), '|', strictDelete(sa,1));
var pa=Object.preventExtensions([1]);
pa[3]=1; print('sloppy noext array', pa.length, pa[3]);
print('strict noext array', strictSet(pa,3), '|', strictSet(pa,0), '|', strictLength(pa,0), pa.length);
var grow=[1]; print('range', strictLength(grow,-1), '|', strictLength(grow,1.5), '|', strictLength(grow,4294967296), grow.length);
function sloppyRange(a){ try { a.length=-1; return 'ok' } catch(e){ return err(e) } }
print('sloppy range', sloppyRange([1]));
var open={}; print('strict open', strictSet(open,'k'), open.k, strictDelete(open,'k'), strictDelete(open,'absent'));
"#;

const IDENTITY: &str = r#"
function is(a,b){ return Object.is(a,b) }
var o={}, other={};
print(is(NaN,NaN), is(0,-0), is(-0,-0), is(0,0), is(1,1), is(1,2), is(Infinity,Infinity), is(Infinity,-Infinity));
print(is('a','a'), is('a','b'), is('',''), is('1',1), is(o,o), is(o,other), is([],[]), is(o,'[object Object]'));
print(is(undefined,undefined), is(null,null), is(null,undefined), is(), is(undefined), is(0), is(true,true), is(true,1), is(false,0));
print(is(0/0,NaN), is(1/-Infinity,-0), is(-0+0,0), is(1e308*10,Infinity));
"#;

const PROTOTYPES: &str = r#"
function protoOf(o){ try { return Object.getPrototypeOf(o) } catch(e){ return err(e) } }
var base={q:1}, mid=Object.setPrototypeOf({m:2}, base), leaf=Object.setPrototypeOf({}, mid);
print(protoOf(leaf)===mid, protoOf(mid)===base, protoOf(Object.setPrototypeOf({},null)), leaf.q, leaf.m, 'q' in leaf);
print(Object.setPrototypeOf(leaf,base)===leaf, protoOf(leaf)===base, leaf.m, leaf.q);
print(setProto(null,{}), '|', setProto(undefined,null), '|', setProto({},5), '|', setProto({},undefined), '|', setProto({},'s'), '|', setProto({}));
print(setProto(5,null), setProto('s',{}), setProto(true,null), Object.setPrototypeOf(5,null), Object.setPrototypeOf('s',{}));
print(protoOf(null), '|', protoOf(undefined), '|', protoOf());
print(setProto(base,leaf), '|', setProto(base,mid), '|', setProto(base,base), '|', setProto(base,null));
print(protoOf(base), leaf.q);
var locked=Object.preventExtensions(Object.setPrototypeOf({a:1}, base)), keep=protoOf(locked);
print(setProto(locked,{}), '|', setProto(locked,keep), '|', setProto(locked,null));
var fz=Object.freeze(Object.setPrototypeOf({}, base)); print(setProto(fz,{}), '|', setProto(fz,null));
var ar=[1,2]; var pa={tag:1}; print(setProto(ar,pa), ar.length, ar.tag, protoOf(ar)===pa, ar[1]);
var shadow=Object.setPrototypeOf({v:'own'}, {v:'inherited', w:'up'}); print(shadow.v, shadow.w, keysOf(shadow), hasOwn(shadow,'w'));
var viaProto={}; viaProto.__proto__=base; print(protoOf(viaProto)===base, viaProto.q);
"#;

const GETTERS: &str = r#"
var log=[], order=[];
var basic={get b(){order.push('b:'+(this===basic));return 2},1:'one',get a(){order.push('a:'+(this===basic));return 1}};
print(show(Object.values(basic)), order.join(','));
order=[];
print(entriesOf(basic), order.join(','));

// A getter can delete, hide, reveal or add keys after the snapshot.
var mutate={get a(){log.push('a');delete mutate.b;Object.defineProperty(mutate,'c',{enumerable:false});Object.defineProperty(mutate,'d',{enumerable:true});mutate.f=6;return 1}};
Object.defineProperty(mutate,'b',{value:2,enumerable:true,configurable:true});
Object.defineProperty(mutate,'c',{value:3,enumerable:true,configurable:true});
Object.defineProperty(mutate,'d',{value:4,enumerable:false,configurable:true});
print(show(Object.values(mutate)), log.join(','), Object.keys(mutate).join(','));
log=[];
var mutate2={get a(){log.push('a');delete mutate2.b;Object.defineProperty(mutate2,'c',{enumerable:false});Object.defineProperty(mutate2,'d',{enumerable:true});mutate2.f=6;return 1}};
Object.defineProperty(mutate2,'b',{value:2,enumerable:true,configurable:true});
Object.defineProperty(mutate2,'c',{value:3,enumerable:true,configurable:true});
Object.defineProperty(mutate2,'d',{value:4,enumerable:false,configurable:true});
print(entriesOf(mutate2), log.join(','));

// A deleted own key is skipped even when its prototype has the same name.
var proto={b:99};
var inherited={get a(){delete inherited.b;return 1}};
Object.setPrototypeOf(inherited, proto);
Object.defineProperty(inherited,'b',{value:2,enumerable:true,configurable:true});
print(show(Object.values(inherited)), show(Object.entries(inherited)));

// A later key is read after an earlier getter updates it.
var update={get a(){update.b=9;return 1},b:2};
print(show(Object.values(update)), update.b);

// Symbols are excluded from the snapshot, so their getters never run.
var sym=Symbol('s'), symbolLog=[];
var withSymbol={get a(){symbolLog.push('a');return 1}};
Object.defineProperty(withSymbol, sym, {value: 5, enumerable: true, configurable: true});
print(show(Object.values(withSymbol)), show(Object.entries(withSymbol)), symbolLog.join(','), Object.getOwnPropertySymbols(withSymbol).length);

// A throw reaches the caller and stops the walk.
var throwLog=[];
var throwing={get a(){throwLog.push('a');return 1},get b(){throwLog.push('b');throw new Error('boom')},c:3};
try{Object.values(throwing)}catch(e){print(e.name+'|'+e.message+'|'+throwLog.join(','))}
throwLog=[];
try{Object.entries(throwing)}catch(e){print(e.name+'|'+e.message+'|'+throwLog.join(','))}

// A getter may call Object.values again.
var reentrant={get a(){return Object.values({x:1})[0]},b:2};
print(show(Object.values(reentrant)), entriesOf(reentrant));

// Primitives keep their direct paths.
print(show(Object.values('ab')), entriesOf('ab'));
var units=Object.values('a\ud83d\ude00');
print(units.length, units[0], units[1].charCodeAt(0), units[2].charCodeAt(0));
print(show(Object.values(5)), show(Object.values(true)), show(Object.values(1n)), show(Object.values(Symbol('x'))), entriesOf(0));

// Arrays skip holes and length; typed arrays keep virtual indices first.
var array=[5,,7]; array.x=9;
print(show(Object.values(array)), entriesOf(array));
var typed=new Uint8Array([7,8]); typed.x=1;
print(show(Object.values(typed)), entriesOf(typed), typed[2]);
"#;

fn scripts() -> Vec<(&'static str, String)> {
    [
        ("enumeration", ENUMERATION),
        ("assign", ASSIGN),
        ("integrity", INTEGRITY),
        ("writes", WRITES),
        ("identity", IDENTITY),
        ("prototypes", PROTOTYPES),
        ("getters", GETTERS),
    ]
    .into_iter()
    .map(|(name, body)| (name, format!("{PRELUDE}\n{body}")))
    .collect()
}

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// The expected output of each script, checked against the native shell by
/// `scripts_match_native_jsc`.
const EXPECTED: &[(&str, &str)] = &[
    (
        "enumeration",
        include_str!("object_builtins/enumeration.txt"),
    ),
    ("assign", include_str!("object_builtins/assign.txt")),
    ("integrity", include_str!("object_builtins/integrity.txt")),
    ("writes", include_str!("object_builtins/writes.txt")),
    ("identity", include_str!("object_builtins/identity.txt")),
    ("prototypes", include_str!("object_builtins/prototypes.txt")),
    ("getters", include_str!("object_builtins/getters.txt")),
];

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script) in scripts() {
        let expected = EXPECTED.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(run_ours(&script), expected, "{name}");
    }
}

fn native_jsc() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    path
}

/// Runs the native shell on `script` and kills it after a minute.
fn run_native(script: &str) -> String {
    let mut command = Command::new(native_jsc());
    command
        .args(["-e", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
        command.env("LD_LIBRARY_PATH", PathBuf::from(release).join("lib"));
    }
    let mut child = command.spawn().expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
fn scripts_match_native_jsc() {
    for (name, script) in scripts() {
        assert_eq!(run_ours(&script), run_native(&script), "{name}");
    }
}

/// The completion value, or why the source did not compile or run.
fn eval(source: &str) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script
        .execute_value(50_000_000)
        .map_err(|e| format!("{e:?}"))
}

#[test]
fn builtin_exceptions_unwind_to_the_nearest_handler() {
    let source = r#"
        function inner(x){ return Object.keys(x) }
        function middle(x){ var r = inner(x); print('unreachable'); return r }
        var caught = 'none';
        try { middle(null) } catch (e) { caught = e.name + ': ' + e.message }
        caught
    "#;
    let result = eval(source).unwrap();
    assert_eq!(
        result.to_string(),
        "TypeError: null is not an object (evaluating 'Object.keys(x)')"
    );
}

#[test]
fn uncaught_builtin_exception_is_reported_by_the_shell() {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", "Object.assign(null, {})"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(
        text.contains("Object.assign requires that input parameter not be null or undefined"),
        "{text}"
    );
}

#[test]
fn shadowed_object_is_not_the_builtin() {
    let result = eval("var Object = {keys: 1}; typeof Object.keys").map(|v| v.to_string());
    assert_eq!(result, Ok("number".to_string()));
}

#[test]
fn unknown_object_functions_and_unsupported_wrappers_are_rejected_not_faked() {
    for source in [
        "Object.create(null, {x:{get:undefined}})",
        "Object.defineProperties({}, {x:{get:undefined}})",
        "Object.defineProperty({}, 'a', {get: undefined})",
        "Object.defineProperty({}, 'a', {set: undefined})",
        "Object.getOwnPropertyDescriptor(Object.getPrototypeOf({}), '__proto__')",
        // These would box a primitive into a wrapper object.
        "Object.assign(5, {})",
    ] {
        assert!(eval(source).is_err(), "{source}");
    }
}

#[test]
fn enumerable_getter_walks_share_the_instruction_budget() {
    let source = "let o={get x(){return o.x}};try{Object.values(o)}catch(e){e.name}";
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        code.execute_value(48),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(
        code.execute_value(20_000).unwrap().to_string(),
        "RangeError"
    );
}

#[test]
fn array_results_are_fresh_arrays_with_a_length() {
    let result = eval("var k=Object.keys({a:1,b:2,c:3}); k.length + ':' + k[2] + ':' + (3 in k)");
    assert_eq!(result.unwrap().to_string(), "3:c:false");
}

#[test]
fn results_survive_collections_triggered_while_they_are_built() {
    let source = r#"
        var keep = [];
        var src = {a:'one', b:'two', c:{deep:'three'}, d:'four', 7:'seven'};
        var ok = 0;
        for (var i = 0; i < 4000; i++) {
            var e = Object.entries(src);
            var v = Object.values(src);
            var k = Object.keys(src);
            var t = Object.assign({}, src, 'zz');
            if (e.length === 5 && e[2][1] === 'two' && v[0] === 'seven' && e[3][1].deep === 'three'
                && k[4] === 'd' && t.a === 'one' && t[1] === 'z' && Object.hasOwn(t, 'c')) { ok++ }
            if (i % 997 === 0) { keep[keep.length] = e }
        }
        ok + ':' + keep.length + ':' + keep[2][4][1] + ':' + keep[4][0][0]
    "#;
    assert_eq!(eval(source).unwrap().to_string(), "4000:5:four:7");
}

const SHARED_PROTOTYPES: &str = r#"
let base = {x: 3}, a = Object.create(base), b = {__proto__: base};
print(a.x, b.x, a.__proto__ === base, Object.getPrototypeOf(b) === base);
let data = {["__proto__"]: 6}, bare = Object.create(null);
print(data.__proto__, Object.hasOwn(data, "__proto__"), "__proto__" in bare);
bare.__proto__ = 7;
print(bare.__proto__, Object.getPrototypeOf(bare) === null);
let root = Object.getPrototypeOf({});
print(root === Object.getPrototypeOf(base), Object.getPrototypeOf(root), Object.keys(root).length);
print(Object.getPrototypeOf(0) === (1).__proto__, Object.getPrototypeOf("a") === "b".__proto__, typeof true.__proto__);
print(Array.isArray(Object.getPrototypeOf([])), Object.getPrototypeOf(Object.getPrototypeOf([])) === root);
try { a.__proto__ = a; } catch (e) { print(e.name, e.message); }
try { Object.create(4); } catch (e) { print(e.name, e.message); }
try { Object.setPrototypeOf(root, []); } catch (e) { print(e.name, e.message); }
let child = Object.create([4, 5, 6]), sum=0;
for (let x of child) { sum+=x; child.length=2; }
print(sum, child.length, child[2], Array.isArray(child));
let z = {}; z.__proto__ = []; for (let x of z) {throw "unexpected";}
"#;

#[test]
fn intrinsic_prototype_identity_and_iteration() {
    assert_eq!(
        run_ours(SHARED_PROTOTYPES),
        include_str!("object_builtins/shared.txt")
    );
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn shared_prototypes_match_native() {
    assert_eq!(run_ours(SHARED_PROTOTYPES), run_native(SHARED_PROTOTYPES));
}
