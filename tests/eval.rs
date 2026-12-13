// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    compiler::{Script, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("print(eval('tag: 42'), eval('a: b: if (true) { 7; break a; 8 }'))", "42 7"),
    ("let n=0; a: b: for(let i=0;i<4;i++){for(let j=0;j<2;j++){if(i==1) continue a; if(i==3) break b; n++}} print(n)", "4"),
    ("let s=''; out: try { switch(1){case 1:s+='x';break out} s+='y' } finally { s+='z' } print(s)", "xz"),
    ("try{eval('a: b: if (true) continue a')}catch(e){print(e.name)}", "SyntaxError"),
    ("function f(x=eval('var y=2'),g=()=>y){var y=4;return [y,g(),eval('y')].join()}print(f(),typeof y)", "4,2,4 number"),
    ("function f(x=eval('var y=2'),z=eval('++y')){return z+y}print(f())","6"),
    ("function f(x=eval('var y=2'),y){}try{f()}catch(e){print(e.name)}", "SyntaxError"),
    ("function f(){try{throw 7}catch(x){eval('function x(){return x}');print(x)} print(x())}f()", "7\n7"),
    ("function f(){let a;try{throw 1}catch(x){eval('var x=3');a=x}print(a,x)}f()", "3 undefined"),
    ("let x=1;try{eval('var before;function x(){}')}catch(e){print(e.name,'before' in this)}
      print(eval('\"use strict\";var Number;typeof Number'),typeof Number)", "SyntaxError false\nundefined function"),
    ("let n=4,f=function(){};print(f.constructor('return eval(\\\'n+1\\\')')())", "5"),
    ("let S=Array.isArray;print(Object.prototype.toString.call(S),Function.prototype.toString.call(S).length>0);
       print(Object.prototype.hasOwnProperty.call({x:1},'x'),Array.prototype.slice.call('abc',1).join(),
       Array.prototype.join.call([1,2],'-'),String.prototype.charAt.call('hi',1))",
       "[object Function] true\ntrue b,c 1-2 i"),
    ("let count=0; Object.defineProperty(globalThis,'Object',{get(){count++;return {prototype:{toString(){return this.x}}}}});
       print(Object.prototype.toString.call({x:3}),count)", "3 1"),
    ("var y=4;let F=(function(){}).constructor; print(F('return this.y')())","4"),
    ("function f(x=1){let fn=()=>x;eval('var x=2');print(x,fn(),eval('x'));x=4;
       print(x,eval('x'));with({}) print(x);print(delete x,eval('x'))} f()", "1 2 2\n4 2\n2\nfalse 2"),
    ("var x=4;let y=5;print((function(){}).constructor('return this.x+y')())", "9"),
    ("let k='ev'+'al';let x=42;print(this[k]('x'));function replace(){this.Number=3}replace();print(Number)", "42\n3"),
    ("let read=()=>Number; function replace(){this.Number=23} replace();print(read(),Number)", "23 23"),
    ("let j=JSON; print(typeof j,typeof j.stringify,j.parse('2'))", "object function 2"),
    ("function f(){eval('var isInt32=42');print(isInt32)}f();print(isInt32(1,2),isInt32(1,2.5))","42\ntrue false"),
    ("eval('var JSON=1');print(JSON,globalThis.JSON)", "1 1"),
    ("function f(){let before=()=>Number; eval('var Number={MAX_VALUE:8,isNaN(x){return x+3}}');
       return [before()===Number,Number.isNaN(1),Number.MAX_VALUE].join()}
       print(f(),Number.isNaN(1))", "true,4,8 false"),
    ("function f(){eval('function String(x){this.x=x}');return new String(7).x}
       print(f(),String(3),JSON.stringify([2]))", "7 3 [2]"),
    ("let log=print; eval('function print(x){return 2*x}'); log(print(3),globalThis.print===print);
       let d=Object.getOwnPropertyDescriptor(this,'print');log(d.enumerable,d.writable,d.configurable)",
       "6 true\ntrue true true"),
    ("let r=createGlobalObject();r.eval('var Number=3');print(r.Function('return eval(\\\'Number\\\')')(),typeof Number);
       r.eval('{function JSON(){return 42}}');print(r.JSON(),typeof JSON)", "3 function\n42 object"),
    ("let n=0;Object.defineProperty(globalThis,'isNaN',{configurable:true,get(){n++;return 9},set(v){n++}});
       eval('var isNaN');print(n,isNaN,n);eval('function isNaN(){return 5}');print(n,isNaN())","0 9 1\n1 5"),
    ("Object.defineProperty(this,'x',{writable:true,enumerable:true});eval('function x(){return 1}');
       print(x(),delete x);try{eval('var a;function Infinity(){}')}catch(e){print(e.name,'a' in this)}",
       "1 false\nTypeError false"),
    ("let g=globalThis;globalThis=42;print(eval('globalThis'),Function('return this')()===g);delete g.JSON;
       print(typeof JSON);try{JSON.parse('1')}catch(e){print(e.name)}", "42 true\nundefined\nReferenceError"),
    ("var Number;print(Number===globalThis.Number); var JSON;print(JSON.parse('4')); print(delete JSON,typeof JSON)",
       "true\n4\ntrue undefined"),
    ("eval('var Math=1');print(Math,globalThis.Math)", "1 1"),
    ("function probe(s){try{eval(s)}catch(e){print(e.name)}}
      probe('with(1)#a');probe('with( ){}');probe('with(1)');",
     "SyntaxError\nSyntaxError\nSyntaxError"),
    ("let x=4;let it=eval('function* gen(){yield x; return x+1} gen()');
      print(it.next().value); x=9; print(it.next().value)", "4\n10"),
    ("function handler(x){return eval('({get(t,k,r){return t[k]+x+(r===p)}})')}
      let p=new Proxy({v:3},handler(6));print(p.v,eval('p.v'))","10 10"),
    ("let C=eval('class C { #n=1; #inc(){return ++this.#n} get value(){return this.#inc()} } C');
      let c=new C; print(c.value,eval('c.value'),new C().value)", "2 3 2"),

    ("function h(a){let x=1;eval('{function a(){return 3}}{function x(){}}');print(a(),x)}h(5);
       let y=2;eval('{function y(){}}');print(y)","3 1\n2"),
    ("let o={},s=Symbol(),n=0; print(eval(),eval(null),eval(o,++n)===o,eval(s)===s,eval(7n)===7n,n);
      function f(eval){return eval('2+3')} print(f(x=>x))", "undefined null true true true 1\n2+3"),
    ("let code='x+=4; x*2',x=2;print(eval(code,code='x'),eval(code),eval(''),eval(';;'))",
     "12 6 undefined undefined"),
    ("function f(a){let b=3;let g=()=>eval('a+=b; this.x+arguments[0]');return g()+a}
      print(f.call({x:5},2))","15"),
    ("let f=[];for(let i=0;i<3;i++)f.push(()=>eval('i'));print(f[2](),f[0](),f[1]())","2 0 1"),
    ("let code='3+3';function twice(x){return x*2} let o={get x(){return 5}};
      print(eval('twice(o.x)'),eval('twice')===twice,eval('eval(code)'));", "10 true 6"),
    ("const c=2;try{eval('c=3')}catch(e){print(e.name,c)}
      try{eval('x')}catch(e){print(e.name)}let x=1;
      try{eval('missing')}catch(e){print(e.name)}", "TypeError 2\nReferenceError\nReferenceError"),
    ("function run(s){try{return eval(s)}catch(e){print(e.name);return 0}finally{print('done')}}
      print(run('1+'),run('throw new TypeError()'),run('2+3'))",
      "SyntaxError\ndone\nTypeError\ndone\ndone\n0 0 5"),
    ("function f(){'use strict'; try{eval('missing=1')}catch(e){return e.name}}
      print(f())","ReferenceError"),
    ("let x=8; print(eval('let x=2; const y=x+4; y; let z;'),x,
       eval('3; if(false) 9'),eval('let i=0; while(i<3){++i}'),eval('try{2}finally{3}'))",
      "6 8 undefined 3 2"),
    ("function f(x){'use strict';let g=eval('var x=7; function h(y){return ++x+y} h');
       return [g(1),g(2),x,typeof h].join()}print(f(2))","9,11,2,undefined"),
    ("function make(x){return eval('let v=x; ()=>++v')}
      let a=make(2),b=make(8);print(a(),b(),a(),a===b)","3 9 4 false"),
    ("let x=1; let a=eval('({get n(){return ++x}, set n(v){x=v}})');
      a.n=7; print(a.n,x);
      let C=eval('class C { constructor(v){this.x=v} read(){return this.x} } C');
      print(new C(4).read())","8 8\n4"),
    ("function F(){this.t=eval('new.target')}print(new F().t===F);
      try{eval('new.target')}catch(e){print(e.name)}
      try{eval('return 4')}catch(e){print(e.name)}
      try{eval('let a;let a')}catch(e){print(e.name)}","true\nSyntaxError\nSyntaxError\nSyntaxError"),
    ("let outer=7; print(eval('\"use strict\";var outer=4;outer'),outer);
      try{eval('(()=>{throw 17})()')}catch(e){print(e)}","4 7\n17"),
    ("let a=[];for(let i=0;i<3;i++)a.push(eval('()=>i'));print(a[0](),a[1](),a[2]())","0 1 2"),
    ("let x=1; function f(a){let read=()=>x;let before=read();eval('var x=a+1;var a=5;var y;');
       let g=eval('y=3; ()=>++x');eval('var x;');return [before,read(),g(),a,arguments[0],y].join()}
       print(f(2),x,typeof y)", "1,3,4,5,5,3 1 undefined"),
    ("function f(s){eval(s);return [typeof n,typeof g,g(2),n,eval('g(3)')].join()}
       print(f('var n=1; function g(x){return n+=x}'), typeof g, typeof n)",
       "number,function,3,3,6 undefined undefined"),
    ("var x=1;eval('var y=x+2; function add(a){return y+=a}');print(globalThis.x,y,add(4),globalThis.y);
       globalThis.x=6; print(x,Object.getOwnPropertyDescriptor(globalThis,'x').configurable,
       Object.getOwnPropertyDescriptor(globalThis,'y').configurable);",
       "1 3 7 7\n6 false true"),
    ("let n=0;function f(){let x=1;try{eval('n++; var x=9')}catch(e){print(e.name,n,x)}
       {const z=4;try{eval('function z(){}')}catch(e){print(e.name,z)}}}
      f();try{eval('var n')}catch(e){print(e.name,n)}",
      "SyntaxError 0 1\nSyntaxError 4\nSyntaxError 0"),
    ("function f(){eval('a=3;var b=4');return ()=>eval('++a+ ++b')}
      let fn=f();print(fn(),fn(),globalThis.a,typeof b)","9 11 5 undefined"),
    ("function f(){let x=4;eval('var v=3; function h(){return v+x}');return h}
      let a=f(),b=f();print(a(),b(),a===b,typeof v,typeof h)","7 7 false undefined undefined"),
    ("let x=0;function f(){x=eval('var x=1; 5');return x} print(f(),x)","1 5"),
    ("var a=1;eval('var b=2');function f(){eval('var a=4'); print(a,delete a,a)}
       f();print(delete a,delete b,typeof b)","4 true 1\nfalse true undefined"),
    ("function f(){eval('var a={x:4, getX(){return this.x}}');return a.getX()}print(f())","4"),
    ("let x=1; function f(){let x=9; let indirect=eval;
       return [eval('x'),(0,eval)('x'),globalThis.eval('x'),indirect('x'),eval?.('x')].join()}
       print(f(),typeof eval,globalThis.eval===eval,eval.length,eval.name)", "9,1,1,1,1 function true 1 eval"),
    ("let x=4;function f(){'use strict';let x=9;let g=eval;g('var a=2;x++;');
      print(g('this')===globalThis,g('typeof arguments'),x,a)}
      f();print(x,globalThis.a,eval.call(null,'x'),eval.apply({},['x']))", "true undefined 9 2\n5 2 5 5"),
    ("let x=3;function f(eval){let x=6;return eval('x')}
      print(f(eval),f(x=>x),eval(5,globalThis.eval=x=>x+2),eval(3))","6 x 5 5"),
    ("let e=eval;try{e('x')}catch(err){print(err.name)}let x=4;
      let f=e('let hidden=x;()=>++hidden');print(f(),f(),typeof hidden);
      try{e('throw 22')}catch(n){print(n)}try{new eval('2')}catch(err){print(err.name)}",
      "ReferenceError\n5 6 undefined\n22\nTypeError"),
    ("let x=1; function f(){let x=7;print(eval(...['x']),eval('x'),(eval)('x'))}f()", "7 7 7"),
    ("let x=1;function make(){'use strict';let x=4;
        return Function('a','b','return [a+b,x,typeof anonymous,this===globalThis,arguments.length].join()')}
       let f=make();x=2;print(f(3,4),f.name,f.length,typeof f,Function.length,Function.name,Function===globalThis.Function)",
       "7,2,undefined,true,2 anonymous 2 function 1 Function true"),
    ("let F=Function;let C=new F('a,b','this.sum=a+b; this.ctor=new.target');
       let c=new C(3,4);print(c.sum,c.ctor===C,c instanceof C,Function()(),new Function('return 9')())",
       "7 true true undefined 9"),
    ("let f=Function('a','b=2','...r','return [a,b,r.length,arguments.length].join()');
       print(f.length,f(3),f(1,3,5),Function('\"use strict\";return this')(), Function('a','a','return a')(1,2))",
       "1 3,2,0,1 1,3,1,3 undefined 2"),
    ("let x=2; let f=eval('Function(\"x\", \"return eval(code)\")');let code='x+=3; x';
       print(f(5),x,Function('return ()=>++x')()(),x);",
       "8 2 3 3"),
    ("let n=0;function check(a,b){try{Function(a,b)}catch(e){print(e.name)}}
       check('a,b','return )');check('a,a','\"use strict\";');check('a=2','\"use strict\";');
       check('a) { n++ } //','return 4');check('a/*','*/ n++');check('x','} n++; {');
       check(Symbol(),'');print(n)",
       "SyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nTypeError\n0"),
    ("let log=''; function part(n,s){log+=n;return s}
       let f=new Function(...[part(1,'x'),part(2,'return x+1')]);print(log,f(4));
       try{Function('throw 8')()}catch(e){print(e)}",
       "12 5\n8"),
    ("let f=Function('a// end','return a // end');print(f(4),Function(3)(),Function(null)(),Function('return this.x').call({x:2}))","4 undefined undefined 2"),
    ("let log='';function arg(n,v){log+=n;return v}
      let a={get toString(){log+='g';return function(){log+='t';return this}},valueOf(){log+='v';return 'x'}};
      let b={[Symbol.toPrimitive](hint){log+=hint;return 'return x+1'}};
      let f=new Function(arg(1,a),arg(2,b));print(log,f(2))","12gtvstring 3"),
    ("let log='';let x={get toString(){log+='a';throw 6}},y={toString(){log+='b';return 'return 2'}};
       try{Function(x,y)}catch(e){print(e,log)}
       try{Function(Symbol(),y)}catch(e){print(e.name,log)}
       try{Function({toString(){return {}},valueOf(){return this}})}catch(e){print(e.name)}",
       "6 a\nTypeError a\nTypeError"),
    ("let F=Function;let o={toString(){globalThis.Function=()=>0;return 'return 5'}};
       print(F(o)(),Function(),F===Function)","5 0 false"),
    ("let f=Function('return 4');let p=Function.prototype;
       print(f instanceof Function,eval instanceof Function,Function instanceof Function,
          p===Object.getPrototypeOf(f),p.constructor===Function,typeof p,p());
       print(f.constructor('return 8')(),(function(){}) instanceof Function, (()=>0) instanceof Function);
       try{new p()}catch(e){print(e.name)}","true true true true true function undefined\n8 true true\nTypeError"),
    ("function f(x,s){return eval(s)}
       function g(x,s){let y=42; return eval(s)}
       let s='()=>++x',a=f(1,s),b=f(5,s),c=g(9,s);gc();
       print(a(),b(),c(),f(10,'x*2'),a(),b(),c(),a===b)","2 6 10 20 3 7 11 false"),
    ("function make(n){eval('var y=n;function next(){return ++y}');return next}
       let a=make(1),b=make(2);globalThis.saved=a;gc();
       print(saved(),b(),a===b,Function('return 1')===Function('return 1'))","2 3 false false"),
    ("let s='let a=1; ()=>++a';let f=eval;let a=f(s),b=f(s);gc();
      print(a(),a(),b());let x=7;let g=Function('return x');x++;gc();print(g())","2 3 2\n8"),
    ("let k='ev'+'al',x=2;function f(){let x=9;return globalThis[k]('x')}print(f())","2"),
    ("function f(){eval('var eval = x=>x+1');return eval(2)}
       print(f(),eval('2+2'))","3 4"),
    ("function check(s){try{eval(s)}catch(e){print(e.name)}}
       check('let superman; let superman');check('super.x');
       check('\"use strict\"; with({}){}');check('\"use strict\"; eval=1')",
       "SyntaxError\nSyntaxError\nSyntaxError\nSyntaxError"),
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str, budget: usize) -> String {
    let mut lines = Vec::new();
    script(source)
        .execute_value_with_output(budget, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

#[test]
fn eval_cases() {
    for &(source, expected) in CASES {
        assert_eq!(output(source, 100_000), expected, "{source}");
    }
}

#[test]
fn only_a_direct_reference_emits_call_direct_eval() {
    let compiled = script("eval('2');(0,eval)('2');eval?.('2');globalThis.eval('2')");
    let count = jsc_rs::bytecode::instructions(&compiled.bytecode().bytes)
        .filter(|instruction| instruction.as_ref().unwrap().opcode().name == "op_call_direct_eval")
        .count();
    assert_eq!(count, 1);
}

#[test]
fn dynamic_execution_limits() {
    let repeat = script("let n=3;let f=eval('()=>++n');f()");
    for _ in 0..2 {
        assert_eq!(repeat.execute_value(1000).unwrap().to_string(), "4");
    }
    for source in [
        "Function('let n=200;while(n-->0){}')()",
        "Function(' '.repeat(300))",
        "eval('let n=200;while(n-->0){}')",
        "eval(' '.repeat(300))",
        "let s='eval(s)';eval(s)",
        "let f=eval;let s='f(s)';f(s)",
        "let f=Function('return f()');f()",
    ] {
        assert!(
            matches!(
                script(source).execute_value(200),
                Err(Error::BudgetExceeded(_))
            ),
            "{source}"
        );
    }
    assert_eq!(
        script("let s='eval(s)';try{eval(s)}catch(e){e.name}")
            .execute_value(500_000)
            .unwrap()
            .to_string(),
        "RangeError"
    );
    for (source, expected) in [
        ("eval(' '.repeat(17000))", "eval source limit"),
        ("Function(' '.repeat(17000))", "eval source limit"),
        ("eval('('.repeat(70)+'1'+')'.repeat(70))", "eval syntax"),
        (
            "class C { #v=3; f(){return eval('this.#v')} } new C().f()",
            "eval syntax",
        ),
        (
            "Function(['return 2'])",
            "Function intrinsic object conversion",
        ),
    ] {
        assert!(
            matches!(script(source).execute_value(100_000),Err(Error::Unsupported{opcode,..}) if opcode==expected),
            "{source}"
        );
    }
}
#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_eval() {
    for &(source, _) in CASES {
        compare(source);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn pinned_eval_stress() {
    let stress =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    for file in [
        "eval-func-decl-in-block-scope-and-bind-to-top-eval-scope.js",
        "eval-func-decl-block-scoping-reassign.js",
        "eval-func-decl-in-global.js",
        "eval-func-decl-in-frozen-global.js",
        "eval-func-decl-by-the-same-name-as-callee.js",
        "eval-func-decl-within-eval-duplicate-declaration.js",
        "eval-func-decl-with-let-const-class.js",
        "regress-88440831.js",
        "hashbang.js",
        "private-identifier-syntax-error.js",
        "use-strict-directive-reserved-word-as-parameter-or-function-name.js",
    ] {
        let source = std::fs::read_to_string(stress.join(file)).unwrap();
        compare(&source);
    }
    // Bound the stress harness on both sides. Preserve each script body.
    for file in [
        "eval-func-decl-in-global-of-eval.js",
        "eval-func-decl-in-eval-within-block-with-let.js",
        "eval-func-decl-within-eval-with-reassign-to-var.js",
        "eval-func-decl-within-eval-without-reassign-to-let.js",
        "eval-func-decl-block-with-remove.js",
        "eval-func-decl-block-with-var-and-remove.js",
        "eval-func-decl-block-with-var-sinthesize.js",
        "direct-eval-set-to-42.js",
        "eval-that-is-not-eval.js",
        "eval-script-contains-null-character.js",
    ] {
        let source = std::fs::read_to_string(stress.join(file)).unwrap();
        compare(&format!("const testLoopCount=3;\n{source}"));
    }
}

fn compare(source: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let reference = Command::new("timeout")
        .arg("20s")
        .arg(&native)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        reference.status.success() && reference.stderr.is_empty(),
        "{source}\n{reference:?}"
    );
    assert_eq!(
        output(source, 200_000),
        String::from_utf8(reference.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}
