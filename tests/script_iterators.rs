// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::{self, compile};
use std::{env, path::PathBuf, process::Command};

fn native(source: &str) -> String {
    let native = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded native wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let result = Command::new(native)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(200_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

fn check(cases: &[(&str, &str)], live: bool) {
    for &(source, expected) in cases {
        if live {
            assert_eq!(native(source), expected, "{source}");
        }
        assert_eq!(output(source), expected, "{source}");
    }
}

const PROTOCOL: &[(&str, &str)] = &[
    (
        "for(let next of [undefined,null,1,false,{toString(){throw 'unexpected'}},Symbol(),3n]){
            try{Array.from({[Symbol.iterator](){return {next}}})}catch(e){print(e.message)}}",
        "undefined is not a function\nnull is not a function\n1 is not a function\nfalse is not a function\nObject is not a function\nSymbol() is not a function\n3 is not a function",
    ),
    (
        "for(let v of [{},true,false,42,3n,Symbol(),{[Symbol.iterator]:0}]){
         try{for(let x of v){}}catch(e){print(e.message)}}",
        "{} is not iterable\ntrue is not iterable\nfalse is not iterable\nnumber is not iterable\nvalue is not iterable\nvalue is not iterable\n{} is not iterable",
    ),
    (
        "let n=0;let it={get next(){print('get next');return function(){print('next',this===it,arguments.length);n++;return {get done(){print('done');return n>2},get value(){print('value');return n}}}},get return(){print('bad')}};
         let src={get [Symbol.iterator](){print('method');src=null;return function(){print('open',this===orig,arguments.length);return it}}};let orig=src;
         for(let x of src){print(x);Object.defineProperty(it,'next',{value:0,configurable:true});continue}",
        "method\nopen true 0\nget next\nnext true 0\ndone\nvalue\n1\nnext true 0\ndone\nvalue\n2\nnext true 0\ndone",
    ),
    (
        "let n=0;let it={next(){n++;return {done:n>3,get value(){print('v',n);return n}}},return(){print('close',this===it,arguments.length);return {}}};let src={[Symbol.iterator](){n=0;return it}};
         let [,b]=src;print(b);let []=src;let [a,...rest]=src;print(a,rest.join());print([...src].join())",
        "v 1\nv 2\nclose true 0\n2\nclose true 0\nv 1\nv 2\nv 3\n1 2,3\nv 1\nv 2\nv 3\n1,2,3",
    ),
    (
        "function probe(kind){let it={[Symbol.iterator](){return this},next(){return {value:7}},get return(){print('get',kind);if(kind===1)throw 'getter';return function(){if(kind===2)throw 'call';return 4}}};try{for(let x of it){if(kind===1||kind===2)throw 'body';if(kind===3)return x;break}}catch(e){print(e.name||e)}}
         probe(1);probe(2);probe(3);probe(4)",
        "get 1\nbody\nget 2\nbody\nget 3\nTypeError\nget 4\nTypeError",
    ),
    (
        "function test(it){let src={[Symbol.iterator](){return it}};try{print([...src].length)}catch(e){print(e.name||e)}}
         test(1);test({});test({next(){return 1}});test({next(){return {get done(){throw 'done'}}},return(){print('bad')}});test({next(){return {get value(){throw 'value'}}},return(){print('bad')}})",
        "TypeError\nTypeError\nTypeError\ndone\nvalue",
    ),
    (
        "let it={[Symbol.iterator](){return this},next(){return {}},return(){print('close');throw 'cleanup'}};function fail(){throw 'default'}
         try{let [x=fail()]=it}catch(e){print(e)}
         try{for(let x of it){break}}catch(e){print(e)}",
        "close\ndefault\nclose\ncleanup",
    ),
    (
        "function run(src){src[Symbol.iterator]=function(){return [6].values()};print([...src].join())}
         run([1]);run(new Set([2]));run(new Map([[1,2]]));run(new Uint8Array(2));run((function*(){yield 5})());String.prototype[Symbol.iterator]=function(){return [9].values()};print([...'ab'].join())",
        "6\n6\n6\n6\n6\n9",
    ),
    (
        "let p=Object.getPrototypeOf([].values());let old=p.next;let n=0;p.next=function(){n++;return old.call(this)};for(let x of [2,3]){p.next=null;p.return=function(){print('close');return {}};if(x===3)break}print(n)",
        "close\n2",
    ),
];

#[test]
fn script_iterators_protocol() {
    check(PROTOCOL, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_protocol() {
    check(PROTOCOL, true)
}

const ACCESSORS: &[(&str, &str)] = &[
    (
        "let a=[0,2,3],it=a.entries();Object.defineProperty(a,0,{get(){print('nested',it.next().value[1]);return 8}});let result=[...it];print(result[0].join(),result[1].join(),it.next().done)",
        "nested 2\n0,8 2,3 true",
    ),
    (
        "let n=0;Object.defineProperty(String.prototype,Symbol.iterator,{get(){'use strict';print(this==='hi',++n);return function(){'use strict';print(this==='hi');return [3].values()}}});print([...'hi'].join())",
        "true 1\ntrue\n3",
    ),
    (
        "let source=new Uint8Array([8,9]);let p=Object.getPrototypeOf([].values());let old=p.next;Object.defineProperty(p,'next',{get(){print('next');return old}});p.return=function(){print('return');return {}};for(let x of source){print(x);break}",
        "next\n8\nreturn",
    ),
    (
        "let n=0;let it={next(){return {done:++n>1,value:7}},return(){print('closed');return {}}};let src=new Proxy({},{get(t,k,r){print(k===Symbol.iterator);return function(){return it}}});let [v]=src;print(v)",
        "true\nclosed\n7",
    ),
];

#[test]
fn script_iterators_accessors() {
    check(ACCESSORS, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_accessors() {
    check(ACCESSORS, true)
}

const LIFETIME: &[(&str, &str)] = &[
    (
        "function make(){let held={id:27};let n=0;let it={get next(){return function(){fullGC();n++;return {done:n>3,value:held}}},return(){gc();print(this.self===this,held.id);return {}}};it.self=it;return {[Symbol.iterator](){return it}}}
         for(let x of make()){gc();print(x.id);break}",
        "27\ntrue 27",
    ),
    (
        "function* g(){let n=0;let it={[Symbol.iterator](){return this},next(){return {done:++n>2,value:{x:n}}},return(){fullGC();print('return',n);return {}}};for(let v of it){try{yield ()=>v.x}finally{gc();print('finally',v.x)}}}let a=g();let f=a.next().value;fullGC();a.return();print(f())",
        "finally 1\nreturn 1\n1",
    ),
];

#[test]
fn script_iterators_lifetime() {
    check(LIFETIME, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_lifetime() {
    check(LIFETIME, true)
}

const BUDGET_CASES: &[&str] = &[
    "let it={n:0,[Symbol.iterator](){return this},next(){return {done:++this.n>12,value:this.n}}};Array.from(it,x=>{print(x);return x});17",
    "let it={n:0,[Symbol.iterator](){return this},next(){return {done:++this.n>12,value:this.n}}};Map.groupBy(it,x=>{print(x);return x%2});17",
    "let n=0;let it={[Symbol.iterator](){return this},next(){if(n<12)print(n);return {done:++n>12,value:[n,n]}}};Object.fromEntries(it);17",
    "let it={n:0,[Symbol.iterator](){return this},next(){return {done:++this.n>12,value:this.n}}};for(let x of it)print(x);17",
    "let n=0;let src={[Symbol.iterator](){return {next(){if(n<12)print(n);return {done:++n>12}}}}};[...src];17",
];
#[test]
fn next_and_consumer_share_instruction_limits() {
    for source in BUDGET_CASES {
        let code = script(source);
        let mut observed = 0;
        let result = code.execute_value_with_output(200, |_| observed += 1);
        assert!(
            matches!(result, Err(jsc_rs::interpreter::Error::BudgetExceeded(_))),
            "{source} {result:?}"
        );
        assert!((1..12).contains(&observed), "{observed}");
        let mut full = 0;
        assert_eq!(
            code.execute_value_with_output(10000, |_| full += 1)
                .unwrap()
                .to_number(),
            17.
        );
        assert_eq!(full, 12);
    }
}

#[cfg(feature = "baseline-jit")]
#[test]
fn opt_in_baseline_preserves_suspensions_and_limits() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;
    for &(source, expected) in PROTOCOL
        .iter()
        .chain(ACCESSORS)
        .chain(LIFETIME)
        .chain(ARRAY_FROM)
        .chain(CONSUMERS)
        .chain(CONSTRUCTORS)
        .chain(STRINGS)
        .chain(BORROWED)
        .chain(ARGUMENTS)
    {
        let mut lines = Vec::new();
        execute_script_with_baseline_and_output(&script(source), 200_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
    for source in BUDGET_CASES {
        let mut observed = 0;
        let result =
            execute_script_with_baseline_and_output(&script(source), 200, |_| observed += 1);
        assert!(matches!(
            result,
            Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
        ));
        assert!((1..12).contains(&observed), "{observed}");
    }
}

const ARRAY_FROM: &[(&str, &str)] = &[
    (
        "let src={get [Symbol.iterator](){print('method');return function(){let n=0;return {get next(){print('next');return function(){return {done:++n>2,value:n}}}}}},get length(){throw 'unexpected'}};
         try{Array.from(src,null)}catch(e){print(e.name)}
         print(Array.from(src).join());print(Array.from(src,function(x,i){return x+this.n+i},{n:2}).join())",
        "TypeError\nmethod\nnext\n1,2\nmethod\nnext\n3,5",
    ),
    (
        "let src={get [Symbol.iterator](){print('method');return null},get length(){print('length');return {valueOf(){print('coerce');return 2.9}}},get 0(){print('zero');return 8},get 1(){print('one');return 9}};
         print(Array.from(src,x=>{print('map',x);return x}).join())",
        "method\nlength\ncoerce\nzero\nmap 8\none\nmap 9\n8,9",
    ),
    (
        "let it={n:0,[Symbol.iterator](){return this},next(){return {value:this.n++,done:this.n>2}},get return(){gc();print('closed');throw 'secondary'}};
         try{Array.from(it,x=>{throw 'primary'})}catch(e){print(e)}
         let a=[1,2];a[Symbol.iterator]=undefined;print(Array.from(a).join());
         let b=[0];b[Symbol.iterator]=function(){return [3,4].values()};print(Array.from(b,undefined).join())",
        "closed\nprimary\n1,2\n3,4",
    ),
    (
        "let src=new Proxy({0:8,length:1},{get(t,k){print(k===Symbol.iterator?'iterator':k);return t[k]}});print(Array.from(src).join());
         let it=new Map([[2,3]]).keys();Object.defineProperty(it,Symbol.iterator,{value(){return [9].values()}});print(Array.from(it).join())",
        "iterator\nlength\n0\n8\n9",
    ),
    (
        "let n=0;let it={get [Symbol.iterator](){n++;return 1},get length(){throw 5}};try{Array.from(it)}catch(e){print(e.name,n)}
         let s=new Set([4]);s[Symbol.iterator]=null;print(Array.from(s).length);String.prototype[Symbol.iterator]=function(){return [7].values()};print(Array.from('xx').join())",
        "TypeError 1\n0\n7",
    ),
];

#[test]
fn script_iterators_array_from() {
    check(ARRAY_FROM, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_array_from() {
    check(ARRAY_FROM, true)
}

const CONSUMERS: &[(&str, &str)] = &[
    (
        "let src={get [Symbol.iterator](){print('method');return function(){return [1,2,3].values()}}};
         try{Map.groupBy(src,0)}catch(e){print(e.name)}
         let groups=Object.groupBy(src,(x,i)=>i%2);print(groups[0].join(),groups[1].join());
         let k={};print(Map.groupBy(src,x=>k).get(k).join());print(Math.sumPrecise(src))",
        "TypeError\nmethod\n1,3 2\nmethod\n1,2,3\nmethod\n6",
    ),
    (
        "let n=0;let src={[Symbol.iterator](){n=0;return this},next(){return {done:++n>2,value:n}},return(){print('close',n);throw 'cleanup'}};
         try{Map.groupBy(src,x=>{throw 'map'})}catch(e){print(e)}
         try{Object.groupBy(src,x=>({toString(){throw 'key'}}))}catch(e){print(e)}
         try{Object.fromEntries(src)}catch(e){print(e.name)}",
        "close 1\nmap\nclose 1\nkey\nclose 1\nTypeError",
    ),
    (
        "let key={[Symbol.toPrimitive](hint){print(hint);return 'x'}};let pair={get 0(){print('key');return key},get 1(){print('value');gc();return 8}};
         let src={get [Symbol.iterator](){print('open');return function(){return [pair].values()}}};print(Object.fromEntries(src).x)",
        "open\nkey\nvalue\nstring\n8",
    ),
    (
        "let n=0;let it={[Symbol.iterator](){return this},next(){return {done:++n>1,value:{get 0(){print('key');return 'a'},get 1(){throw 'value'}}}},return(){print('return');return {}}};try{Object.fromEntries(it)}catch(e){print(e)}",
        "key\nreturn\nvalue",
    ),
    (
        "let a=[5];a[Symbol.iterator]=function(){return [['k',4]].values()};print(Object.fromEntries(a).k);
         let s=new Set([7]);s[Symbol.iterator]=function(){return [8].values()};print(Object.groupBy(s,x=>'a').a[0]);
         let m=new Map([[1,2]]);m[Symbol.iterator]=function(){return [4].values()};print(Map.groupBy(m,x=>0).get(0)[0])",
        "4\n8\n4",
    ),
];

#[test]
fn script_iterators_consumers() {
    check(CONSUMERS, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_consumers() {
    check(CONSUMERS, true)
}

const CONSTRUCTORS: &[(&str, &str)] = &[
    (
        "let captured;Object.defineProperty(Set.prototype,'add',{get(){print('adder');captured=this;return function(x){print('add',x,this===captured)}}});let xs={get [Symbol.iterator](){print('method');return function(){return [5,6].values()}}};print(new Set(xs)===captured,new Set(null).size)",
        "adder\nmethod\nadd 5 true\nadd 6 true\ntrue 0",
    ),
    (
        "let n=0;let it={[Symbol.iterator](){n=0;return this},next(){return {done:++n>1,value:{get 0(){print('zero');return 'a'},get 1(){throw 'one'}}}},return(){print('closed');throw 'cleanup'}};
         try{new Map(it)}catch(e){print(e)}
         Set.prototype.add=function(){throw 'adder'};try{new Set(it)}catch(e){print(e)}",
        "zero\nclosed\none\nclosed\nadder",
    ),
    (
        "let s=new Set([1,2]);s[Symbol.iterator]=function(){return [7,8].values()};print([...new Set(s)].join());s.forEach(x=>print(x));
         let a=[0];a[Symbol.iterator]=function(){return [['a',3]].values()};print(new Map(a).get('a'));
         let it=new Set([4]).values();it.next=()=>({done:true});print(new Set(it).size)",
        "7,8\n1\n2\n3\n0",
    ),
    (
        "let n=0;let src={get [Symbol.iterator](){print('get');return function(){return {next(){return {done:++n>1,value:1}},return(){print('close');return {}}}}}};
         try{new Map(src)}catch(e){print(e.name)};Set.prototype.add=1;try{new Set(src)}catch(e){print(e.name)}",
        "get\nclose\nTypeError\nTypeError",
    ),
];

#[test]
fn script_iterators_constructors() {
    check(CONSTRUCTORS, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_constructors() {
    check(CONSTRUCTORS, true)
}

const STRINGS: &[(&str, &str)] = &[
    (
        "let it='a😀b'[Symbol.iterator]();print(it[Symbol.iterator]()===it,it.next().value);fullGC();let v=[...it];print(v.length,v[0].length,v[1],it.next().done);try{let f=it.next;f()}catch(e){print(e.name)}",
        "true a\n2 2 b true\nTypeError",
    ),
    (
        "let p=Object.getPrototypeOf(''[Symbol.iterator]());let old=p.next;let n=0;Object.defineProperty(p,'next',{get(){print('get');return function(){n++;return old.call(this)}}});p.return=function(){print('closed',this[Symbol.iterator]()===this);return {}};
         for(let x of 'abc'){print(x);break}let [a]='ab';print(a,n);print(Array.from('xy').join(),n)",
        "get\na\nclosed true\nget\nclosed true\na 2\nget\nx,y 5",
    ),
    (
        "function* g(){yield* 'x'}let proto=Object.getPrototypeOf(''[Symbol.iterator]());proto.return=function(v){print(v);return {value:9,done:true}};let it=g();print(it.next().value);print(it.return(4).value);
         String.prototype[Symbol.iterator]=function(){return [8].values()};print([...g()].join())",
        "x\n4\n9\n8",
    ),
    (
        "let old=String.prototype[Symbol.iterator];String.prototype[Symbol.iterator]=function(){print('method');return old.call(this)};let s=new String('ab');print([...s].join(),[...'cd'].join())",
        "method\nmethod\na,b c,d",
    ),
];

#[test]
fn script_iterators_strings() {
    check(STRINGS, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_strings() {
    check(STRINGS, true)
}

const BORROWED: &[(&str, &str)] = &[
    (
        "let t=new Uint8Array([4,6]);let saved=t[Symbol.iterator];print(saved===t.values,typeof saved);Object.defineProperty(t,Symbol.iterator,{get(){print('get');return function(){print('open');return saved.call(this)}}});print([...t].join());print(Array.from(t,x=>x+1).join());try{saved.call([])}catch(e){print(e.name)}",
        "true function\nget\nopen\n4,6\nget\nopen\n5,7\nTypeError",
    ),
    (
        "let n=0;let a={get length(){print('len',++n);return 2},get 0(){gc();print('zero');return 5},get 1(){print('one');return 6},[Symbol.iterator]:Array.prototype.values};print(Array.from(a).join());
         a[Symbol.iterator]=Array.prototype.keys;print([...a].join());a[Symbol.iterator]=Array.prototype.entries;let [[k,v]]=a;print(k,v)",
        "len 1\nzero\nlen 2\none\nlen 3\n5,6\nlen 4\nlen 5\nlen 6\n0,1\nlen 7\nzero\n0 5",
    ),
    (
        "let a={length:2,0:'a',1:'b',[Symbol.iterator]:Array.prototype.values};let it=a[Symbol.iterator]();print(it.next().value,[...it].join());a.length=3;print([...it].length);
         let s=new Set([3]);s[Symbol.iterator]=Array.prototype.values;print([...s].length)",
        "a b\n0\n0",
    ),
    (
        "let a=[4,5];let p=new Proxy(a,{get(t,k){print(k===Symbol.iterator?'method':k);return t[k]}});print([...p].join())",
        "method\nlength\n0\nlength\n1\nlength\n4,5",
    ),
    (
        "let obj={get length(){throw 'length'},[Symbol.iterator]:Array.prototype.values};let p=Object.getPrototypeOf([].values());p.return=function(){print('unexpected');return {}};try{let [x]=obj}catch(e){print(e)}",
        "length",
    ),
];

#[test]
fn script_iterators_borrowed() {
    check(BORROWED, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_borrowed() {
    check(BORROWED, true)
}

const ARGUMENTS: &[(&str, &str)] = &[
    (
        "function f(x,y){let obj=arguments,method=obj[Symbol.iterator];print(method===Array.prototype.values);delete obj[Symbol.iterator];try{print([...obj])}catch(e){print(e.name)}
         print(Array.from(obj).join());obj[Symbol.iterator]=function(){x=7;return method.call(this)};print([...obj].join())}f(1,2)",
        "true\nTypeError\n1,2\n7,2",
    ),
    (
        "function f(){'use strict';let p=Object.getPrototypeOf([].values());p.return=function(){print('close');return {}};let [x]=arguments;print(x);arguments.length={valueOf(){print('length');return 1}};print([...arguments].join())}f(9,8)",
        "close\n9\nlength\nlength\n9",
    ),
    (
        "function f(){arguments.length={};print([...arguments].length)}f(1);
         let n=0;let a=[1];Object.defineProperty(a,Symbol.iterator,{get(){print(++n);return Array.prototype.values}});let [v]=a;print(v)",
        "0\n1\n1",
    ),
];

#[test]
fn script_iterators_arguments() {
    check(ARGUMENTS, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_arguments() {
    check(ARGUMENTS, true)
}

// Pinned ScopedArguments::overrideThings materializes length from the
// formal table when deleting @@iterator. This VM only has direct/cloned
// arguments, which retain the actual count. Distinguish that discrepancy
// from iterator dispatch by observing length before the indexed copy.
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_scoped_arguments_length_difference() {
    let source = "function f(x){let a=arguments;let capture=()=>x;delete a[Symbol.iterator];print(a.length,Array.from(a).join(),capture())}f(1,2)";
    assert_eq!(native(source), "1 1 1");
    assert_eq!(output(source), "2 1,2 1");
}
