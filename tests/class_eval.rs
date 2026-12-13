// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "class C { #v=3; f(){return eval('this.#v')} } print(new C().f())",
        "3",
    ),
    (
        "function make(v){class C{get #n(){return this.#x}set #n(n){this.#x=n} #inc(){return ++this.#x} read(){return eval(\"o=>{o.#n+=2;return [#x in o,o.#inc(),o.#n].join()}\")} #x=v}return new C}let a=make(1),b=make(8),read=a.read();gc();print(read(a));try{read(b)}catch(e){print(e.name)}",
        "true,4,4\nTypeError",
    ),
    (
        "class A{#x=1;#y=3;run(){let a=this;return eval(\"(class { value(){return eval('this.#x+a.#y')} #x=20 })\")}}let B=new A().run();gc();print(new B().value())",
        "23",
    ),
    (
        "class C{static #m(){return this} static run(){return ()=>eval(\"eval('this.#m()')\")}}let f=C.run();gc();print(f()===C)",
        "true",
    ),
    (
        "class C{#x=5;test(){let s='this.#x';for(let f of [()=>eval(\"print(1);if(false)this.#y\"),()=>eval('delete this.#x'),()=>eval('var arguments'),()=>(0,eval)(s),()=>Function('return '+s),()=>eval.call(null,s),()=>eval('super.#x')])try{f()}catch(e){print(e.name)}return function(o){return eval('o.#x')}}}let c=new C;print(c.test()(c))",
        "SyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\n5",
    ),
    (
        "class C{#x;run(){try{eval(\"this.#y\")}catch(e){print(e.message)}try{eval(\"delete this.#x\")}catch(e){print(e.message)}}}new C().run()",
        "Cannot reference undeclared private names: \"#y\"\nCannot delete private field #x.",
    ),
    (
        "class A{constructor(n){this.n=n;this.t=new.target}}class B extends A{constructor(n){try{eval('this')}catch(e){print(e.name)}let go=eval(\"()=>eval('super(n)')\");print(go()===this,eval('this.#f()'),this.t===B);try{eval(\"super(9)\")}catch(e){print(e.name)}print(this.n)}#x=this.n+1;#f(){return this.#x}}new B(7)",
        "ReferenceError\ntrue 8 true\nReferenceError\n7",
    ),
    (
        "let o={};class A{constructor(){print(B.has(o));return o}}class B extends A{static has(v){return eval('#m in v')}#m(){return 5}x=eval('this.#m()');constructor(){(()=>eval(\"super()\"))();print(B.has(o))}}print(new B===o,o.x)",
        "false\ntrue\ntrue 5",
    ),
    (
        "class A{get v(){return this.n}set v(k){this.n=k}m(){return this}static get s(){return this.name}}class B extends A{get f(){return eval(\"()=>{super.v+=2;return [super.v,super['m']()===this].join()}\")}static g(){return ()=>eval(\"super.s\")}}let b=new B;b.n=4;let f=b.f,g=B.g();gc();print(f(),g(),b.n)",
        "6,true B 6",
    ),
    (
        "class A {#x=1; m(){function f(){return eval(\"super.x\")}for(let fn of [f,()=>eval(\"super()\"),()=>eval(\"()=>super()\"),()=>eval(\"function f(){super.x}\")])try{fn()}catch(e){print(e.name)}}}new A().m()",
        "SyntaxError\nSyntaxError\nSyntaxError\nSyntaxError",
    ),
    (
        "class A{}let B=eval(\"(class extends A {#x=9;constructor(){eval('super()')} f(){return eval('this.#x')}})\");gc();print(new B().f())",
        "9",
    ),
    (
        "class A{constructor(v){if(v)throw 6}}class B extends A{constructor(){try{eval(\"super(1)\")}catch(e){print(e)}eval(\"super(0)\");print(this.y)}y=8}new B",
        "6\n8",
    ),
    (
        "for(let s of [\"arguments\",\"{arguments}\",\"()=>arguments\",\"eval('arguments')\",\"async()=>arguments\",\"if(false) arguments\"])try{class C{x=()=>eval(s)}new C().x()}catch(e){print(e.name)}",
        "SyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError",
    ),
    (
        "class A{get v(){return this.#v}#v=2}class C extends A{#n=4; x=()=>eval(\"this.#n+super.v\");static #x=()=>eval(\"()=>arguments\");static test(){try{this.#x()}catch(e){print(e.message)}}}let f=new C().x;gc();print(f());C.test()",
        "6\nUnexpected identifier 'arguments'. arguments is not valid in this context.",
    ),
    (
        "class C{x=eval(\"(function(a=arguments){return a.length})()\");y=eval(\"({m(){return eval('arguments[0]')}}).m(8)\");z=()=> (function(){return eval(\"arguments.length\")})(1,2);static{print(eval(\"arguments.length\"),typeof eval(\"()=>arguments\")())}}let c=new C;print(c.x,c.y,c.z())",
        "0 object\n0 8 2",
    ),
    (
        "class A{static m(){return this}}class B extends A{static #x=3;static {print(eval(\"super.m()===this\"),eval(\"this.#x\"))}static y=eval(\"super.m()===this\")}print(B.y)",
        "true 3\ntrue",
    ),
    (
        "try{class C{x=eval(\"super()\")}new C}catch(e){print(e.name,e.message)}try{class C{static x=()=>eval(\"eval('arguments')\")}C.x()}catch(e){print(e.name)}",
        "SyntaxError Unexpected token '('. super call is not valid in this context.\nSyntaxError",
    ),
    (
        "class Base{constructor(v){this.v=v}}class C extends Base{#x=this.v*2;constructor(v){return eval(\"()=>{super(v);return this.#x}\")}}let f=new C(8);gc();print(f());try{f()}catch(e){print(e.name)}",
        "16\nReferenceError",
    ),
    (
        "let r=createGlobalObject();class C{#n=4;m(){const s=\"this.#n\";try{r.eval(s)}catch(e){print(e instanceof r.SyntaxError)}try{r.Function(\"return \"+s)}catch(e){print(e instanceof r.SyntaxError)}return eval(s)}}print(new C().m())",
        "true\ntrue\n4",
    ),
    (
        "class C{#n=2; f(){return eval(\"o=>o.#n\")} m(){return eval(\"(()=>{let a=this;return class Inner{#n=9;read(){return eval('this.#n')} has(o){return eval('#n in o')}}})()\")}}let c=new C,read=c.f(),D=c.m(),d=new D;gc();print(read(c),d.read(),d.has(c),d.has(d))",
        "2 9 false true",
    ),
    (
        "class A{get x(){return this.v}}class B extends A{constructor(v=eval('super()')){this.v=6;print(v===this)}m(){return eval(\"()=>super.x\")}}let f=new B().m();gc();print(f());Object.setPrototypeOf(B.prototype,{get x(){return 2*this.v}});print(f())",
        "true\n6\n12",
    ),
    (
        "class C{#n=13; *g(){yield 1;return eval(\"this.#n\")}async a(){await 0;return eval(\"this.#n+1\")}}let c=new C,it=c.g();it.next();c.a().then(v=>print(v));gc();print(it.next().value)",
        "13\n14",
    ),
];

fn script(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{lines:?} {e:?}"));
    lines.join("\n")
}

#[test]
fn class_eval() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_class_eval() {
    for &(source, expected) in CASES {
        compare(source, expected);
    }
}

fn compare(source: &str, expected: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let result = Command::new("timeout")
        .arg("20s")
        .arg(&native)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{source}\n{result:?}"
    );
    assert_eq!(output(source), expected, "{source}");
    assert_eq!(
        expected,
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}

fn stress(name: &str) -> String {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    eprintln!("{name}");
    std::fs::read_to_string(root.join(format!("{name}.js"))).unwrap()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn native_class_eval_stress() {
    for name in [
        "private-names-available-on-direct-eval",
        "private-brand-installed-after-super-call-from-eval",
        "class-field-eval-arguments-in-nested-scope",
        "private-names-available-on-eval-during-field-initialization",
        "class-fields-private-use-eval",
        "private-access-nested-eval",
        "eval-and-super",
    ] {
        compare(&stress(name), "");
    }
    for (name, loops) in [
        ("class-syntax-super-in-eval", 4),
        ("declared-private-field-in-eval", 1),
        ("undeclared-private-field-in-eval", 2),
    ] {
        let source = stress(name)
            .replace("i < 1e4", "i < 3")
            .replace("i < 1000", "i < 3");
        assert_eq!(source.matches("i < 3").count(), loops, "{name}");
        compare(&source, "");
    }
}

#[test]
fn evaluated_closure_shares_the_instruction_budget() {
    let code = script(
        "class C{#x=0;run(){return eval('()=>{for(let i=0;i<12;i++)this.#x++}')}}new C().run()()",
    );
    assert!(matches!(
        code.execute_value_with_output(300, |_| {}),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    code.execute_value_with_output(100_000, |_| {}).unwrap();
}
