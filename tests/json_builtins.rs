// SPDX-License-Identifier: BSD-3-Clause
//! `JSON.parse` and `JSON.stringify` through the shell.
//!
//! The scripts run through the real compiler and interpreter, and every printed
//! line is the line the native shell printed for the same script (the files in
//! `tests/json_builtins/` were produced by it). The ignored tests compare live:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit cargo test --test json_builtins -- --ignored
//! ```
//!
//! They fail loudly when an environment variable is unset or wrong, and kill a
//! shell that outlives its timeout.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Helpers shared by the scripts. Functions are not values in this engine, so
/// each probe is its own function instead of a callback.
const PRELUDE: &str = r#"
function show(v){ if (v===null) return 'null'; var t=typeof v; if (t==='object'){ var s; if (Array.isArray(v)){ s='['; for(var i=0;i<v.length;i++){ s+=(i?',':'')+show(v[i]) } return s+']' } var ks=Object.keys(v); s='{'; for(var i=0;i<ks.length;i++){ s+=(i?',':'')+ks[i]+':'+show(v[ks[i]]) } return s+'}' } if (t==='string') return '"'+v+'"'; if (t==='number' && 1/v===-Infinity) return '-0'; return t+':'+v }
function err(e){ return e.name+': '+e.message }
function parseOf(s){ try { return show(JSON.parse(s)) } catch(e){ return err(e) } }
function strOf(v,r,sp){ try { return JSON.stringify(v,r,sp) } catch(e){ return err(e) } }
function codes(s){ var r=''; for(var i=0;i<s.length;i++){ r+=(i?',':'')+s.charCodeAt(i) } return r }
"#;

const PARSE: &str = r#"
print(parseOf('null'), parseOf('true'), parseOf('false'), parseOf('0'), parseOf('-0'), parseOf('1.5e3'), parseOf('"s"'), parseOf(' \t\r\n7 '));
print(parseOf('[]'), parseOf('{}'), parseOf('[[]]'), parseOf('[{}]'), parseOf('{"a":{}}'), parseOf('[1,[2,[3,[4]]]]'));
print(parseOf('{"b":1,"a":2,"1":"x","0":"y","b":3}'));
print(parseOf('{"a":1,"a":2,"a":{"b":1,"b":[1]}}'));
print(parseOf('{"__proto__":1,"x":{"__proto__":{"y":2}}}'), parseOf('{"":1,"constructor":2,"toString":3}'));
print(parseOf('[1E3,1e-3,1e+2,0.5,123456789012,9007199254740993,1e400,-1e400,1e-400,0.1e1]'));
print(parseOf('"\\"\\\\\\/\\b\\f\\n\\r\\t\\u0041\\u00e9\\u20ac\\ud83d\\ude00"'));
print(codes(JSON.parse('"\\ud800\\u0000\\udc00x"')), codes(JSON.parse('" ÿ"')));
print(parseOf('{"a":[1,2,{"b":[3,{"c":null}]}],"d":"e"}'));
print(parseOf(' [ 1 , { "a" : [ ] } ] '));
print(parseOf(), parseOf(undefined), parseOf(null), parseOf(5), parseOf(true), parseOf(-0), parseOf(1e21), parseOf(NaN));
print(parseOf({}), parseOf([1]), parseOf([1,2]), parseOf([[1],[2]]), parseOf([]), parseOf(['"a"']));
var shared=JSON.parse('{"a":[1,2],"b":{"c":3}}'); shared.a[2]=3; shared.b.d=4; delete shared.b.c;
print(show(shared), Object.keys(shared).length, Object.hasOwn(shared,'a'), Object.isFrozen(shared), Array.isArray(shared.a), Array.isArray(shared.b));
var twice=JSON.parse('{"x":[]}'), again=JSON.parse('{"x":[]}'); print(twice===again, twice.x===again.x);
var frozen=Object.freeze(JSON.parse('{"a":{"b":1}}')); frozen.a.b=2; frozen.z=1; print(show(frozen));
print(Object.keys(JSON.parse('{"__proto__":{"x":1}}')).length, Object.keys(JSON.parse('{"__proto__":null}')).length, JSON.parse('{"__proto__":null}').__proto__);
print(JSON.parse('[1,2,3]').length, JSON.parse('[[],[[]]]')[1].length, JSON.parse('{"length":9}').length);
print(typeof JSON.parse('1'), typeof JSON.parse('"1"'), typeof JSON.parse('null'), typeof JSON.parse('[]'), typeof JSON.parse('{}'), typeof JSON.parse('true'));
"#;

const PARSE_ERRORS: &str = r#"
function bad(s){ print(JSON.stringify(s)+' => '+parseOf(s)) }
var inputs=['', ' ', '{', '}', '[', ']', '[1,', '[1,]', '[,1]', '[1 2]', '{"a"', '{"a":', '{"a":1', '{"a":1,}', '{"a" 1}', '{1:2}', "{'a':1}", '{a:1}', '{"a":}',
  'nul', 'tru', 'truex', 'undefined', 'NaN', 'Infinity', '-Infinity', 'abc', '"a', '"\\x"', '"\\u12"', '"\\u12G4"', '"\t"', '"\n"', "'a'",
  '01', '-', '-a', '1.', '1.e5', '1e', '1e+', '.5', '+1', '0x10', '1 2', '[1] x', '{} {}', '1,2', '[1}', '{]', '{"a":[1,2}', '[{"a":1]',
  ' 1', '@', '/*c*/1', '{"object": 42', '{"object": 42, "test":{}', '[object Object]', '(1)', ':', ',', '.', '=', ';', '[1.]', '[1e]', '{"a":1.}', '[true false]', '[null,]'];
for (var i=0;i<inputs.length;i++){ bad(inputs[i]) }
print(parseOf('x'.repeat(200)), parseOf('x'.repeat(201)), parseOf('x'.repeat(250)));
function caught(s){ try { JSON.parse(s); return 'no error' } catch(e){ return e.name+' '+(e.name==='SyntaxError')+' '+typeof e.message } }
print(caught('{'), caught('[]'));
function inner(s){ return JSON.parse(s) }
function middle(s){ var v=inner(s); return 'unreachable' }
function outer(s){ try { return middle(s) } catch(e){ return 'caught '+e.name } }
print(outer('['), outer('[1]'));
"#;

const TYPED: &str = r#"
var view=new Int32Array([1,2,3,4,5]);
print(JSON.stringify([].copyWithin.call(view,0,3,4)));
view.label='name';
print(JSON.stringify({v:view}));
print(JSON.stringify(view,['label',2,'0','-0','10',2]));
print(JSON.stringify(new Float64Array([NaN,-0,Infinity,1.5])));
try { JSON.stringify(new BigInt64Array([1n])) } catch(e){ print(e.name); }
print(JSON.stringify(new BigInt64Array([1n]),['x']));
var buf=new ArrayBuffer(3,{maxByteLength:5});
var fixed=new Uint8Array(buf,0,3), track=new Uint8Array(buf);
fixed.extra=1; track[0]=7;
buf.resize(1);
print(JSON.stringify([fixed,track]));
buf.transfer();
print(JSON.stringify([fixed,track]));
"#;

const STRINGIFY: &str = r#"
var o={a:[1,{b:undefined,c:null,d:'x"y\n',e:[undefined,NaN,Infinity,-0,1e21,0.1,true,false]}],f:{},g:[]};
print(strOf(o));
print(strOf(undefined), strOf(), strOf(null), strOf(NaN), strOf(Infinity), strOf(-0), strOf(1e21), strOf(0.1), strOf(123456789012), strOf(true), strOf(false));
print(strOf('a'), strOf(''), strOf('a"b\\c\n\t\u0000\u001f\u007f  '), strOf('\ud800'), strOf('\udc00\ud800'), strOf('😀'));
print(strOf([]), strOf({}), strOf([[]]), strOf([{}]), strOf({a:{}}), strOf([undefined]), strOf([,]), strOf([1,,3]), strOf({a:undefined}), strOf({a:undefined,b:undefined}));
var holes=[]; holes[3]=1; holes.extra='x'; print(strOf(holes), holes.length);
print(strOf({b:1,a:2,3:'x',1:'y',z:{2:1,1:2}}));
var withProto=Object.setPrototypeOf({own:1},{inherited:2}); print(strOf(withProto), strOf([withProto]));
print(strOf({e:[undefined,function_free()]}));
function function_free(){ return 1 }
var e1=JSON.parse('{"k":[1]}'); print(strOf(e1), strOf(JSON.parse(strOf(e1)))===strOf(e1));
var fz=Object.freeze({a:[1]}); print(strOf(fz), strOf(Object.preventExtensions([1,2])));
var s=''; for (var i=0;i<20;i++){ s+=String.fromCharCode(i)+String.fromCharCode(0xd7ff+i) } print(strOf(s).length, strOf(s)===strOf(JSON.parse(strOf(s))));
var big=[]; for (var i=0;i<300;i++){ big[i]={id:i,name:'item'+i,tags:['a','b'],nested:{v:i/4}} } var text=strOf(big); print(text.length, JSON.parse(text)[299].nested.v, strOf(JSON.parse(text))===text);
var ropeText='x'.repeat(40000)+'y"'.repeat(40000); var quoted=strOf(ropeText); print(quoted.length, quoted.charAt(40001), strOf([ropeText]).length, JSON.parse(quoted)===ropeText, JSON.parse(strOf({k:ropeText})).k.length);
print(typeof strOf({}), typeof strOf(undefined), strOf({}).length);
"#;

const BOXED_GAP: &str = r#"
var fields=['a'], gap=new String('!');
gap.toString=function(){fields[0]='b';gc();return '--'};
print(JSON.stringify({a:1,b:2},fields,gap));
var width=new Number(1);
width.valueOf=function(){return 2.5};
print(JSON.stringify([0],null,width));
print(JSON.stringify([1],null,new String('...')));
var p=Proxy.revocable([],{});p.revoke();
try {JSON.stringify({},p.proxy,gap)}catch(e){print(String(e))}
"#;

const INDENT: &str = r#"
var d={a:[1,{b:2,c:[]},{}],e:'x',f:{g:null}};
print(strOf(d,null,2));
print(strOf(d,null,'--'));
print(strOf(d,null,'abcdefghijklmnop'));
print(strOf([[],{}],null,4), strOf([],null,2), strOf({},null,2), strOf([1],null,20), strOf({a:1},null,0), strOf({a:1},null,''));
print(strOf({a:1},null,-3), strOf({a:1},null,2.9), strOf({a:1},null,0.5), strOf({a:1},null,NaN), strOf({a:1},null,Infinity).length, strOf({a:1},null,-Infinity));
print(strOf({a:1},null,true), strOf({a:1},null,false), strOf({a:1},null,null), strOf({a:1},null,undefined), strOf({a:1},null,{}), strOf({a:1},null,[2]));
print(strOf({a:[1]},null,10).length, strOf({a:[1]},null,11).length, strOf({a:[1]},null,'12345678901').length, strOf({a:[1]},null,'12345678901234567890')===strOf({a:[1]},null,'1234567890'));
print(codes(strOf([1],null,'\ud800')), codes(strOf([1],null,' ')), codes(strOf({a:[]},null,'\t')));
print(strOf([1,[2,[3,[4,[5]]]]],null,1));
print(strOf({a:undefined,b:[undefined,function_free2()]},null,3));
function function_free2(){ return 2 }
print(strOf('x',null,2), strOf(5,null,2), strOf(null,null,2), strOf(undefined,null,2), strOf([undefined],null,2));
var ropeSpace='x'.repeat(40000)+'y'.repeat(40000); print(strOf({a:1},null,ropeSpace), strOf([1],null,ropeSpace).length);
var space=' '.repeat(5)+'|'; print(strOf({a:1},null,space), strOf({a:1},null,'ab'+'cd'));
"#;

const REPLACER: &str = r#"
var o={a:1,b:{a:5,z:1,c:[{a:1,q:2}]},c:3};
print(strOf(o,['c','a']), strOf(o,['a','b']), strOf(o,['b','c','a','z','q']));
print(strOf({1:1,2:2,a:3},[1]), strOf({1:1,2:2,a:3},[1,'a',2]), strOf({1:1.5,'1.5':2},[1.5]), strOf({'-0':1,0:2},[-0]));
print(strOf({a:1},['a','a','a']), strOf({a:1,b:2},['b','a','b']), strOf({a:1},[]), strOf([{a:1},{b:2}],['a']), strOf([1,2,[3]],['x']));
print(strOf({a:1},[true,'a',null,undefined,{},['a'],1]), strOf({true:1,null:2,undefined:3,a:4},[true,null,undefined,'a']));
print(strOf({a:1},{}), strOf({a:1},5), strOf({a:1},'a'), strOf({a:1},null), strOf({a:1},undefined), strOf({a:1},true), strOf({a:{b:1}},{a:1}));
var inherited=Object.setPrototypeOf({own:1},{up:2}); print(strOf(inherited,['up','own','missing']));
print(strOf({a:{b:1,c:2},d:[{b:3,e:4}]},['b','d','c'],2));
print(strOf({a:undefined,b:1},['a','b']), strOf(undefined,['a']), strOf('x',['a']), strOf({a:1},['a'],'  '));
var many=[]; for (var i=0;i<500;i++){ many[i]='k'+(i%50) } var wide={}; for (var i=0;i<60;i++){ wide['k'+i]=i } print(strOf(wide,many).length, strOf(wide,['k3','k1','k2']));
print(strOf({a:1,b:2},'b'), strOf({a:1,b:2},['b'],'x'));
"#;

const CYCLES: &str = r#"
var a={x:1}; a.self=a;
var b=[1]; b[1]=b;
var c={p:{q:[{}]}}; c.p.q[0].back=c;
var d1={}, d2={d1:d1}; d1.d2=d2;
print(strOf(a), '|', strOf(b), '|', strOf(c), '|', strOf(d1), '|', strOf([a]), '|', strOf({k:b}));
print(strOf(a,['x']), '|', strOf(a,['self']), '|', strOf(a,null,2), '|', strOf(b,null,'x'));
var shared={s:1}; var dag={a:shared,b:shared,c:[shared,shared]}; print(strOf(dag));
var diamond={}; var left={d:diamond}, right={d:diamond}; diamond.v=1; print(strOf({l:left,r:right}));
a.self=undefined; print(strOf(a)); a.self=null; print(strOf(a));
var arrA=[]; var arrB=[arrA]; arrA[0]=arrB; print(strOf(arrA), strOf(arrB), strOf([arrA, arrA]));
var ok=[]; var inner=[]; ok[0]=inner; ok[1]=inner; print(strOf(ok));
print(strOf(a), strOf({fresh:1}));
var parsed=JSON.parse('{"a":{"b":[]}}'); parsed.a.b[0]=parsed.a; print(strOf(parsed)); parsed.a.b[0]=1; print(strOf(parsed));
"#;

const BOUNDS: &str = r#"
function build(n){ var o=[]; for (var i=0;i<n;i++){ o=[o] } return o }
function lenOf(n){ try { return JSON.stringify(build(n)).length } catch(e){ return err(e) } }
print(lenOf(100), lenOf(5000), lenOf(20000), lenOf(100000));
function buildObj(n){ var o={}; for (var i=0;i<n;i++){ o={k:o} } return o }
function lenObj(n){ try { return JSON.stringify(buildObj(n)).length } catch(e){ return err(e) } }
print(lenObj(100), lenObj(20000), lenObj(100000));
function parsed(n){ try { var v=JSON.parse('['.repeat(n)+']'.repeat(n)); return 'ok' } catch(e){ return err(e) } }
function parsedObj(n){ try { var v=JSON.parse('{"a":'.repeat(n)+'1'+'}'.repeat(n)); return 'ok' } catch(e){ return err(e) } }
print(parsed(1000), parsed(100000), parsedObj(1000), parsedObj(100000));
function roundTrip(n){ var v=JSON.parse('['.repeat(n)+']'.repeat(n)); try { return JSON.stringify(v).length } catch(e){ return err(e) } }
print(roundTrip(19000), roundTrip(100000));
function dag(n){ var s=[]; for (var i=0;i<n;i++){ s=[s,s] } return s }
function dagLen(n){ try { return JSON.stringify(dag(n)).length } catch(e){ return err(e) } }
print(dagLen(0), dagLen(10), dagLen(18));
function longArray(n){ var a=[]; a[n]=1; try { return JSON.stringify(a).length } catch(e){ return err(e) } }
print(longArray(1000), longArray(100000), longArray(4294967294));
function longString(n){ var s='x'.repeat(n); try { return JSON.stringify([s,s,s]).length } catch(e){ return err(e) } }
print(longString(1000), longString(70000));
function again(){ try { JSON.stringify(build(100000)) } catch(e){ } return JSON.stringify([1,[2]]) } print(again());
function oom(){ var a=[]; var str='a'; for (var i=0;i<8;i++){ str+=str; str+=String.fromCharCode(i,i)+str.trimLeft() } for (var i=0;i<10000;i++){ a.push(str) } try { return JSON.stringify(a).length } catch(e){ return err(e) } }
print(oom());
"#;

const MIXED: &str = r#"
var churn=0, kept=[];
for (var i=0;i<400;i++){
  var v=JSON.parse('{"i":'+i+',"s":"v'+i+'","a":[1,2,{"n":"x'+i+'"}],"o":{"p":{"q":"deep'+i+'"}}}');
  var t=JSON.stringify(v);
  if (JSON.parse(t).o.p.q==='deep'+i && t.length>40) churn++;
  if (i%97===0) kept[kept.length]=v;
}
print(churn, kept.length, show(kept[2]), JSON.stringify(kept[3]));
var big='['; for (var i=0;i<3000;i++){ big+=(i?',':'')+'{"k":"'+i+'","v":['+i+','+(i*2)+']}' } big+=']';
var parsed=JSON.parse(big); print(parsed.length, parsed[2999].v[1], JSON.stringify(parsed).length===big.length);
var obj={}; for (var i=0;i<200;i++){ obj['key'+i]=[i,{x:i}] } var round=JSON.parse(JSON.stringify(obj)); print(Object.keys(round).length, round.key199[1].x, JSON.stringify(round)===JSON.stringify(obj));
var o1=JSON.parse('{"a":1}'); var o2=JSON.parse(JSON.stringify(o1)); o2.a=2; print(o1.a, o2.a, JSON.stringify(Object.assign({}, o1, {b:[1]})));
print(JSON.stringify(Object.keys(JSON.parse('{"b":1,"a":2}'))), JSON.stringify(Object.entries(JSON.parse('{"b":1}'))), JSON.stringify(Object.values({x:[1,2],y:'z'})));
print(JSON.stringify(JSON.stringify({a:1})), JSON.parse(JSON.stringify(JSON.stringify({a:1}))));
"#;

fn scripts() -> Vec<(&'static str, String)> {
    [
        ("parse", PARSE),
        ("parse_errors", PARSE_ERRORS),
        ("stringify", STRINGIFY),
        ("typed", TYPED),
        ("indent", INDENT),
        ("boxed_gap", BOXED_GAP),
        ("replacer", REPLACER),
        ("cycles", CYCLES),
        ("bounds", BOUNDS),
        ("mixed", MIXED),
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
    ("parse", include_str!("json_builtins/parse.txt")),
    (
        "parse_errors",
        include_str!("json_builtins/parse_errors.txt"),
    ),
    ("stringify", include_str!("json_builtins/stringify.txt")),
    ("typed", include_str!("json_builtins/typed.txt")),
    ("indent", include_str!("json_builtins/indent.txt")),
    ("boxed_gap", include_str!("json_builtins/boxed_gap.txt")),
    ("replacer", include_str!("json_builtins/replacer.txt")),
    ("cycles", include_str!("json_builtins/cycles.txt")),
    ("bounds", include_str!("json_builtins/bounds.txt")),
    ("mixed", include_str!("json_builtins/mixed.txt")),
];

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script) in scripts() {
        let expected = EXPECTED.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(run_ours(&script), expected, "{name}");
    }
}

fn env_path(name: &str) -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os(name).unwrap_or_else(|| panic!("set {name} for the live comparison")),
    );
    assert!(path.exists(), "{name} does not exist: {}", path.display());
    path
}

/// Runs `command` and kills it after `seconds`.
fn run_with_timeout(mut command: Command, seconds: u64) -> Output {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().expect("the shell starts");
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("shell timed out after {seconds}s");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}

fn native_command(shell: &Path) -> Command {
    let mut command = Command::new(shell);
    if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
        command.env("LD_LIBRARY_PATH", PathBuf::from(release).join("lib"));
    }
    command
}

fn run_native(script: &str) -> String {
    let shell = env_path("NATIVE_JSC");
    assert!(shell.is_file(), "NATIVE_JSC is not a file");
    let mut command = native_command(&shell);
    command.args(["-e", script]);
    let out = run_with_timeout(command, 120);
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

fn eval(source: &str) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script
        .execute_value(50_000_000)
        .map_err(|e| format!("{e:?}"))
}

#[test]
fn syntax_errors_unwind_to_the_nearest_handler() {
    let source = r#"
        function inner(s){ return JSON.parse(s) }
        function middle(s){ var v = inner(s); print('unreachable'); return v }
        var caught = 'none';
        try { middle('{"a":') } catch (e) { caught = e.name + ': ' + e.message }
        caught
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        "SyntaxError: JSON Parse error: Unexpected EOF"
    );
}

#[test]
fn uncaught_errors_are_reported_by_the_shell() {
    for (source, message) in [
        (
            "JSON.parse('{')",
            "SyntaxError: JSON Parse error: Expected '}'",
        ),
        (
            "var a = []; a[0] = a; JSON.stringify(a)",
            "TypeError: JSON.stringify cannot serialize cyclic structures.",
        ),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(!out.status.success(), "{out:?}");
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(text.contains(message), "{text}");
    }
}

#[test]
fn shadowed_json_is_not_the_builtin() {
    let result = eval("var JSON = {parse: 1}; typeof JSON.parse").map(|v| v.to_string());
    assert_eq!(result, Ok("number".to_string()));
}

#[test]
fn json_methods_are_available_through_the_global_object_value() {
    let value = eval("var j = JSON; typeof j.parse + ':' + j.stringify([j.parse('43')])");
    assert_eq!(value.unwrap().to_string(), "function:[43]");
}

#[test]
fn revivers_are_callable_values() {
    for source in [
        "function r(k, v) { return v } JSON.parse('1', r)",
        "JSON.parse('1', function (k, v) { return v })",
    ] {
        assert_eq!(eval(source).unwrap().to_string(), "1");
    }
}

#[test]
fn replacers_and_to_json_run_on_the_vm() {
    for (source, expected) in [
        ("JSON.stringify({toJSON(){return 1}})", "1"),
        ("JSON.stringify([{__proto__:{toJSON(){return 1}}}])", "[1]"),
        ("JSON.stringify({}, function (k, v) { return v })", "{}"),
    ] {
        assert_eq!(eval(source).unwrap().to_string(), expected);
    }
}

#[test]
fn raw_json_requires_a_valid_primitive() {
    assert_eq!(
        eval("JSON.stringify(JSON.rawJSON('1'))")
            .unwrap()
            .to_string(),
        "1"
    );
    assert_eq!(eval("JSON.isRawJSON({})").unwrap().to_string(), "false");
    for source in [
        "JSON.rawJSON('1 2')",
        "JSON.rawJSON('[]')",
        "JSON.rawJSON('{}')",
    ] {
        assert!(eval(source).is_err(), "{source}");
    }
}

#[test]
fn a_reviver_or_replacer_that_is_not_a_function_is_ignored() {
    let source = r#"
        JSON.stringify(JSON.parse('{"a":[1,2]}', 5)) + JSON.stringify(JSON.parse('[1]', {}), null) +
        JSON.stringify({a:1}, 'x') + JSON.stringify({a:1}, {a:1})
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        r#"{"a":[1,2]}[1]{"a":1}{"a":1}"#
    );
}

#[test]
fn a_million_levels_parse_and_a_deep_result_survives_collections() {
    let source = r#"
        var v = JSON.parse('['.repeat(1000000) + ']'.repeat(1000000));
        var depth = 0;
        var node = v;
        while (node.length) { node = node[0]; depth++ }
        depth
    "#;
    assert_eq!(eval(source).unwrap().to_string(), "999999");
}

/// Runs the pinned upstream stress files that this engine can express, and
/// the ones it cannot, in both shells, and reports a table of the outcomes.
fn upstream_outcomes() -> Vec<(String, String, String)> {
    let root = env_path("WEBKIT_SOURCE").join("JSTests/stress");
    let native = env_path("NATIVE_JSC");
    let mut rows = Vec::new();
    for (name, _) in UPSTREAM {
        let path = root.join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let mut theirs = native_command(&native);
        theirs.arg(&path);
        let mut ours = Command::new(env!("CARGO_BIN_EXE_jsc"));
        // The surrogate-pair corpus runs a second quoting algorithm in
        // JavaScript for each of several thousand strings.
        if *name == "json-stringify-surrogate-pairs.js" {
            ours.args(["--max-instructions", "150000000"]);
        }
        ours.arg(&path);
        let theirs = run_with_timeout(theirs, 120);
        let ours = run_with_timeout(ours, 120);
        let summarize = |out: &Output| {
            if out.status.success() {
                "pass".to_string()
            } else {
                let text = String::from_utf8_lossy(&out.stdout).into_owned()
                    + &String::from_utf8_lossy(&out.stderr);
                let line = text.lines().next().unwrap_or("").trim();
                format!("fail: {}", line.chars().take(90).collect::<String>())
            }
        };
        rows.push((name.to_string(), summarize(&theirs), summarize(&ours)));
    }
    rows
}

/// The upstream `JSTests/stress` files about JSON that finish on their own in
/// the native shell without an engine flag or `$vm`. `None` must pass in both
/// shells. `Some(text)` passes natively and fails here, with `text` in the
/// failure: the feature the file needs that this engine does not have. A file
/// that moves from one state to the other fails the live test.
const UPSTREAM: &[(&str, Option<&str>)] = &[
    ("json-parse-very-nested.js", None),
    ("json-undefined-prop-skip.js", None),
    ("json-surrogate-pair.js", None),
    ("json-stringify-no-arguments.js", None),
    ("json-stringify-integer.js", None),
    ("json-parse-recursive-error-check-in-debug.js", None),
    ("json-parse-syntax.js", None),
    // The million-object chain exhausts the shell budget before serialization.
    ("json-stringify-stack-overflow.js", Some("BudgetExceeded")),
    ("self-reference-json-stringify-overflow.js", None),
    // A revoked replacer throws before the gap can run its conversion hook.
    (
        "json-stringify-gap-calculation-should-be-after-replacer-check.js",
        None,
    ),
    ("json-stringify-space-fast-path.js", None),
    ("json-stringify-empty-array-property.js", None),
    ("json-stringify-surrogate-pairs.js", None),
    ("json-stringify-out-of-memory.js", None),
    ("json-fast-stringifier-on-cyclic-structure.js", None),
    // The outer catch handles the missing Intl binding at runtime. Native
    // JSC gets further and catches a syntax error. This checks only that
    // both scripts finish, leaving Intl.Locale support untested.
    ("json-range-error.js", None),
];

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and WEBKIT_SOURCE"]
fn upstream_stress_files_in_both_shells() {
    let rows = upstream_outcomes();
    let width = rows.iter().map(|(name, _, _)| name.len()).max().unwrap();
    for (name, native, ours) in &rows {
        println!("{name:width$}  native={native}  rust={ours}");
    }
    for (name, native, ours) in rows {
        let (_, gap) = UPSTREAM.iter().find(|(file, _)| *file == name).unwrap();
        assert_eq!(native, "pass", "{name}: the native shell must pass it");
        match gap {
            None => assert_eq!(ours, "pass", "{name}"),
            Some(reason) => assert!(
                ours.starts_with("fail") && ours.contains(reason),
                "{name}: expected a failure mentioning {reason:?}, got {ours:?}"
            ),
        }
    }
}
