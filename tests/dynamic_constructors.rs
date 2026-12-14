// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{compiler::compile, interpreter::Error};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        r#"print(typeof Function("try{}catch({a}){}"));
print(Function("try{throw {a:42}}catch({a}){return a}")());
try{Function("try{}catch([x,x]){}")}catch(e){print(e.name,e.message,e.line)}"#,
        "function\n42\nSyntaxError Unexpected identifier 'x'. Cannot declare a lexical variable twice: 'x'. 3",
    ),
    (
        r#"for(let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]){
let f=C("x","return x"),g=new C("x","return x"), p=C.prototype, d=Object.getOwnPropertyDescriptor(p,"constructor");
print(C.name,C.length,C===p.constructor,d.writable,d.configurable,Object.getPrototypeOf(C)===(C===Function?Function.prototype:Function),f!==g,f instanceof C,g instanceof Function,f.name,f.length,typeof f.prototype)
}"#,
        "Function 1 true true true true true true true anonymous 1 object\nAsyncFunction 1 true false true true true true true anonymous 1 undefined\nGeneratorFunction 1 true false true true true true true anonymous 1 object\nAsyncGeneratorFunction 1 true false true true true true true anonymous 1 object",
    ),
    (
        r#"let log='',p={},N=new Proxy(function(){},{get(t,k){gc();log+='p';return p}});
for (let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]) {
 log='';let f=Reflect.construct(C,{get length(){log+='l';return 1},get 0(){log+='a';return {toString(){log+='s';gc();return 'return 42'}}}},N);
 try{Reflect.construct(C,[')'],N)}catch(e){print(Object.getPrototypeOf(f)===p,log,e.name)}
}"#,
        "true lasp SyntaxError\ntrue lasp SyntaxError\ntrue lasp SyntaxError\ntrue lasp SyntaxError",
    ),
    (
        r#"let r=createGlobalObject(), x=4; r.eval('var x=5');let D=r.eval('(function D(){})');D.prototype=3;let i=0,cs=r.eval('[Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]');
for(let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]) {
 let F=cs[i++], f=Reflect.construct(C,['return x'],D);
 print(F!==C,F instanceof r.Function,Object.getPrototypeOf(f)===F.prototype, f instanceof F, f instanceof C)
}
print(Reflect.construct(Function,['return x'],D)(),Reflect.construct(r.Function,['return x'],Function)())"#,
        "true true true true false\ntrue true true true false\ntrue true true true false\ntrue true true true false\n4 5",
    ),
    (
        r#"class F extends Function { constructor(...a){super(...a);this.k=new.target} run(){return this()} }
let f=new F({toString(){return 'return 9'}});gc();print(f.k===F,f instanceof F,f.run(),new f() instanceof f);
function N(){}let b=Function.bind(null,'x'),z=Reflect.construct(b,['return x*2'],N);print(z(4),z instanceof N,new b('return x')(4))"#,
        "true true 9 true\n8 true 4",
    ),
    (
        r#"let n=0,N=new Proxy(function(){},{get(){n++;throw 7}});for(let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]){try{Reflect.construct(C,[{toString(){throw 6}}],N)}catch(e){print(e,n)}try{Reflect.construct(C,[''],N)}catch(e){print(e,n)}}"#,
        "6 0\n7 1\n6 1\n7 2\n6 2\n7 3\n6 3\n7 4",
    ),
    (
        r#"let log='';function v(t){log+='e';return {get [Symbol.toPrimitive](){log+='g';return function(h){log+=h;gc();return t}}}}
for (let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]){log='';let f=C(v('x'),v('y'),v('return x+y'));print(f.length,log,f.name)}"#,
        "2 eeegstringgstringgstring anonymous\n2 eeegstringgstringgstring anonymous\n2 eeegstringgstringgstring anonymous\n2 eeegstringgstringgstring anonymous",
    ),
    (
        r#"let a=['x','y'], b=[{toString(){gc();return "return x+y"}}];print(Function(a,b)(2,3));
let log='',o={get [Symbol.toStringTag](){log+='t';throw 7}},last={toString(){log+='X';return ''}};try{Function(o,last)}catch(e){print(e,log)}
let v={get toString(){log+='s';return ()=>({})},valueOf(){log+='v';return 'return 8'}};print(Function(v)(),log);print(Function(/ab/).toString().includes('/ab/'))"#,
        "5\n7 t\n8 tsv\ntrue",
    ),
    (
        r#"let log='',p=new Proxy({toString(){return 'return 6'}},{get(t,k){log+=typeof k==='symbol'?'P':k;return t[k]},has(){throw 5}});print(Function(p)(),log);
let a=[];a.join=function(){return 'return 9'};print(Function(a)());try{Function(Object.create(null))}catch(e){print(e.name)}"#,
        "6 PtoString\n9\nTypeError",
    ),
    (
        r#"let r=createGlobalObject(),cs=r.eval('[Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]');
for(let C of cs){
 for(let x of [Symbol(),{[Symbol.toPrimitive](){return Symbol()}},{toString(){return {}},valueOf(){return {}}}])try{C(x)}catch(e){print(e.name,e instanceof r.TypeError)}
 try{C({toString(){return ')'}})}catch(e){print(e instanceof r.SyntaxError,e.line,e.stack.split('\n').filter(x=>x.includes(C.name+'@')).length)}
}"#,
        "TypeError true\nTypeError true\nTypeError true\ntrue 3 1\nTypeError true\nTypeError true\nTypeError true\ntrue 3 1\nTypeError true\nTypeError true\nTypeError true\ntrue 3 1\nTypeError true\nTypeError true\nTypeError true\ntrue 3 1",
    ),
    (
        r#"let log='', f=Function({toString(){log+='A';return 'a//'}},{toString(){log+='B';return 'b'}}, {toString(){log+='C';return 'return a'}});print(f.length,f(3),log);let t={toString(){log+='!';return 'return 4'}};try{Function(Symbol(),t)}catch(e){print(e.name,log)}"#,
        "1 3 ABC\nTypeError ABC",
    ),
    (
        r#"for(let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]){let f=C('return arguments.callee');let r=f();if(C===Function)print(r===f);else if(C.name==='GeneratorFunction')print(r.next().value===f);else if(C.name==='AsyncFunction')r.then(x=>print(x===f));else r.next().then(x=>print(x.value===f))}
drainMicrotasks();
let f=Function("n","return n ? n*arguments.callee(n-1) : 1");print(f(5));let g=Function("n=1","return arguments.callee");try{print(g()===g)}catch(e){print(e.name)}
function h(){return arguments}let a=h(),k='callee';print(a[k]===h);a[k]=2;print(a[k],delete a[k],k in a)
"#,
        "true\ntrue\ntrue\ntrue\n120\nTypeError\ntrue\n2 true false",
    ),
    (
        r#"let f=Function("n","if(!n)return arguments.callee;gc();return arguments.callee(n-1)"),g=f;f=null;gc();print(g(3)===g);
let h=Function("return eval('arguments.callee')");print(h()===h);
let i=Function("return ()=>arguments.callee")();gc();print(i()()()===i());
try{Function("'use strict'; return arguments.callee")()}catch(e){print(e.name)}"#,
        "true\ntrue\ntrue\nTypeError",
    ),
    (
        r#"for(let args of [['a,a','"use strict"; return 1'],['a=1','"use strict"; return 1'],['eval','"use strict"'],['x)', 'return 1'],['...x,y',''],['a','let a'],['a=',''],['a','return ('],['a','throw\n2'],['a','return import.meta'],['a', 'throw new TypeError("oops")']])try{Function(...args)()}catch(e){print(e.name,e.message,e.line)}"#,
        "SyntaxError Invalid parameters or function name in strict mode. 3\nSyntaxError 'use strict' directive not allowed inside a function with a non-simple parameter list. 3\nSyntaxError Invalid parameters or function name in strict mode. 4\nSyntaxError Unexpected token ')'. Expected an opening '{' at the start of a function body. 2\nSyntaxError Unexpected token ','. Rest parameter should be the last parameter in a function declaration. 1\nSyntaxError Cannot declare a let variable twice: 'a'. 4\nSyntaxError Unexpected token ')' 2\nSyntaxError Unexpected token '}' 4\nSyntaxError Cannot have a newline after 'throw'. 4\nSyntaxError import.meta is only valid inside modules. 3\nTypeError oops 3",
    ),
    (
        r#"for(let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]){for(let n of ['await','yield'])try{C(n,'')}catch(e){print(C.name,e.message,e.line)}}
let f=Function('a=(()=>2)()', 'return a');print(f(),f.length);"#,
        "AsyncFunction Cannot use 'await' as a parameter name in an async function. 1\nGeneratorFunction Cannot use 'yield' as a parameter name in a generator function. 1\nAsyncGeneratorFunction Cannot use 'await' as a parameter name in an async function. 1\nAsyncGeneratorFunction Cannot use 'yield' as a parameter name in a generator function. 1\n2 0",
    ),
    (
        r#"let hit=false; for(let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]) {
 let n=0;for(let args of [['a) {hit=true} //',''],['/*','*/'],['x','} function f(){hit=true'],['...r,',''],['x','"use strict";with({}){}'],['{x},x','']])try{C(...args)}catch(e){if(e instanceof SyntaxError)n++}
 print(n,hit)
}"#,
        "6 false\n6 false\n6 false\n6 false",
    ),
    (
        r#"let f=Function('π','/*🌿*/\r\nreturn π+"🪻"');print(f('α'),f.toString() === 'function anonymous(π\n) {\n/*🌿*/\r\nreturn π+"🪻"\n}');
try{Function('α','\r\n\u2028throw new TypeError("x")')()}catch(e){print(e.line,e.column,e.stack.split('@')[0])}"#,
        "α🪻 true\n5 20 anonymous",
    ),
    (
        r#"for(let C of [Function,(async()=>{}).constructor,(function*(){}).constructor,(async function*(){}).constructor]) {let log='', P=new Proxy(C,{get(t,k){if(k==='prototype')log+='p';return t[k]}});let f=P('return 42'),g=new P({toString(){gc();return 'return 7'}});print(typeof P,f instanceof C,g instanceof C,log)}"#,
        "function true true p\nfunction true true p\nfunction true true p\nfunction true true p",
    ),
    (
        r#"let r=createGlobalObject(),o={};Object.defineProperty(o,'make',{get:r.Function});gc();let f=o.make;print(f.name,f instanceof r.Function,f());let P=new Proxy(Function,{construct(t,a,n){return Reflect.construct(t,a,n)}});print(new P('return 12')())"#,
        "anonymous true undefined\n12",
    ),
    (
        r#"let r=createGlobalObject();r.eval('var x=22');let x=17;Promise.resolve('return x').then(Function).then(f=>print(f(),f instanceof Function));Promise.resolve({toString(){gc();return 'return x'}}).then(r.Function).then(f=>print(f(),f instanceof r.Function));Promise.resolve(')').then(r.Function).catch(e=>print(e instanceof r.SyntaxError));gc();drainMicrotasks()"#,
        "17 true\n22 true\ntrue",
    ),
    (
        r#"let r=createGlobalObject(), log='';r.eval('var x=7');let A=r.eval('(async()=>{}).constructor'), G=r.eval('(async function*(){}).constructor');
let a=A('f','let v=await Promise.resolve(x);return f(v)')(v=>v+2), i=G('yield await x;return 8')();
print(a instanceof r.Promise,Object.getPrototypeOf(i) instanceof r.Object);a.then(x=>print('a',x));i.next().then(x=>print('i',x.value,x.done));i.next().then(x=>print('i',x.value,x.done));gc();drainMicrotasks()"#,
        "true true\na 9\ni 7 false\ni 8 true",
    ),
    (
        r#"let G=(function*(){}).constructor,g=G('x','try{yield x;return yield x+1}finally{yield 7}'),i=g(3);print(i.next().value);gc();print(i.next().value,i.return(9).value,i.next().value);
let A=(async()=>{}).constructor;A('await 2;throw new TypeError("late")')().catch(e=>print(e.name,e.message));gc();drainMicrotasks()"#,
        "3\n4 7 9\nTypeError late",
    ),
    (
        r#"var x=4;let F=Function;Function=()=>9;print(Function(),F('return x')());with({Function:()=>7})print(Function(),F('return x')());print(eval('Function()'))"#,
        "9 4\n7 4\n9",
    ),
    (
        r#"let v=3;Promise.resolve('return v').then(Function).then(f=>{gc();print(f())})"#,
        "3",
    ),
    (
        r#"var x=4;let k='con'+'structor';let F=(()=>{})[k];print(F('return this.x')())"#,
        "4",
    ),
    (
        r#"var x=4;let {constructor:F}=function(){};print(F('return x')())"#,
        "4",
    ),
    (
        r#"var x=4;let k='con'+'structor'; print([].sort[k]('return this.x')())"#,
        "4",
    ),
    (
        r#"var y=5;function make({constructor: C},y){return C("return this.y")};let h=make(()=>1,9);print(h());let F;({constructor:F}=()=>1);print(F('return y')())"#,
        "5\n5",
    ),
    (
        r#"var q=7;let k='con'+'structor';let base=(async()=>{}),F=base[k];let a=F('return this.q');base[k]=()=>0;gc();print(a instanceof F);a().then(v=>print(v));drainMicrotasks()"#,
        "true\n7",
    ),
    (
        r#"let r=createGlobalObject(),D=r.eval("Function"),obj={Function:D};r.eval('var x=3');let x=2;with(obj){print(Function('return x')(),eval("Function('return x')()"))}
let saved=Function;eval('function Function(x){return x+1}');print(Function(3),saved('return x')())"#,
        "3 3\n4 2",
    ),
    (
        r#"let A=(async()=>{}).constructor,p=A.prototype;Object.defineProperty(p,"constructor",{value:function(x){return x},configurable:true});print((async()=>{}).constructor(8));let f=A("return 2");print(f instanceof A)"#,
        "8\ntrue",
    ),
    (
        r#"var x=1;let k='con'+'structor';function f(){}print(f[k].call(null,'return this.x')());print(Reflect.construct(f[k],['return this.x'])())"#,
        "1\n1",
    ),
    (
        r#"let anonymous=3;let f=Function("return anonymous");gc();print(f.name,f(),Function("anonymous","return anonymous")(9))"#,
        "anonymous 3 9",
    ),
    (
        r#"var x=3;let F=Reflect.get(()=>1,'constructor'); print(F('return this.x')())"#,
        "3",
    ),
    (
        r#"var x=3;let C=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(()=>{}),'constructor').value;print(C("return this.x")())"#,
        "3",
    ),
    (
        r#"var x=3;const get=Object.getOwnPropertyDescriptor;let C=get(Object.getPrototypeOf(()=>{}),'constructor').value;print(C("return this.x")())"#,
        "3",
    ),
    (
        r#"let F;print((F=Function)('return 3')());let a=F;print((F=()=>9)(),a('return F()')())"#,
        "3\n9 9",
    ),
];

fn run(source: &str) -> String {
    let script = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(500_000, |values| {
            lines.push(
                values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

fn compare(source: &str) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let output = Command::new("timeout")
        .arg("15s")
        .arg(shell)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{source}\n{output:?}"
    );
    assert_eq!(
        run(source),
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}

#[test]
fn limits_follow_the_execution() {
    let script = |source: &str| compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    for source in [
        "Function({toString(){let i=300;while(i-->0){} return ''}})",
        "let A=(async()=>{}).constructor; A('await 1;let n=300;while(n-->0){}')();drainMicrotasks()",
        "let G=(function*(){}).constructor,i=G('yield 1;let j=500;while(j-->0){}')();i.next();gc();i.next()",
        "let A=(async function*(){}).constructor; A('await 1;let i=300;while(i-->0){}')().next();drainMicrotasks()",
        "let C=createGlobalObject().Function;C('return 1'+' '.repeat(1000))",
        "for(let i=0;i<6;i++)Function('return 1'+' '.repeat(200))()",
    ] {
        let compiled = script(source);
        assert!(
            matches!(compiled.execute_value(800), Err(Error::BudgetExceeded(_))),
            "{source}"
        );
        compiled
            .execute_value(80_000)
            .unwrap_or_else(|e| panic!("{source}: {e:?}"));
    }
    let recursion = script("try{Function('return arguments.callee()')()}catch(e){e.name}");
    assert_eq!(
        recursion.execute_value(500_000).unwrap().to_string(),
        "RangeError"
    );
    // A real parser limit must escape the dynamic function's JS catch.
    let unsupported = script("try{Function('('.repeat(70)+'1'+')'.repeat(70))}catch(e){0}");
    assert!(matches!(
        unsupported.execute_value(10_000),
        Err(Error::Unsupported {
            opcode: "eval syntax",
            ..
        })
    ));
}

#[test]
fn source_units_and_wrapper_limit() {
    for (constructor, prefix) in [
        ("Function", "function"),
        ("(async()=>{}).constructor", "async function"),
        ("(function*(){}).constructor", "function*"),
        ("(async function*(){}).constructor", "async function*"),
    ] {
        let wrapper = format!("{prefix} anonymous(\n) {{\n\n}}");
        let max = 16 * 1024 - wrapper.encode_utf16().count();
        let source = format!("let F={constructor};F(' '.repeat({max})).toString().length");
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert_eq!(code.execute_value(100_000).unwrap().to_number(), 16384.);
        let source =
            format!("let F={constructor}; F({{toString(){{return ' '.repeat({max}+1)}}}})");
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(matches!(
            code.execute_value(100_000),
            Err(Error::Unsupported {
                opcode: "eval source limit",
                ..
            })
        ));
    }
    let mut source: Vec<_> = "Function('/*".encode_utf16().collect();
    source.extend([0xd800, 0, 0xdfff]);
    source.extend("*/').toString()".encode_utf16());
    let result = compile(&source).unwrap().execute_value(20_000).unwrap();
    assert!(
        result
            .try_string_units(100)
            .unwrap()
            .windows(3)
            .any(|w| w == [0xd800, 0, 0xdfff])
    );
}

#[test]
fn dynamic_constructors() {
    for &(source, expected) in CASES {
        assert_eq!(run(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_constructors() {
    for &(source, _) in CASES {
        compare(source);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn pinned_constructors() {
    let stress =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    for file in [
        "function-constructor-name.js",
        "function-constructor-semantics.js",
        "generator-function-constructor.js",
        "generator-function-constructor-is-subclassible.js",
        "function-constructor-reading-from-global-lexical-environment.js",
    ] {
        let mut source = std::fs::read_to_string(stress.join(file)).unwrap();
        if file == "function-constructor-reading-from-global-lexical-environment.js" {
            assert!(source.contains("iters = 1000"));
            source = source.replacen("iters = 1000", "iters = 3", 1);
        }
        compare(&source);
    }
}
