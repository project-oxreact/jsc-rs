// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::{ffi::OsStr, path::PathBuf, process::Command};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

const CASES: &[(&str, &str)] = &[
    (
        "let count=0,k={[Symbol.toPrimitive](hint){count++;return hint}};let {[k]:x,...r}={string:7,y:9};print(count,x,Object.keys(r).join(','))",
        "1 7 y",
    ),
    (
        "let calls=0;let {x,...r}={get x(){return ++calls},get y(){return ++calls}};
         print(x,r.y,calls,Object.getOwnPropertyDescriptor(r,'y').writable)",
        "1 2 2 true",
    ),
    (
        "let calls=0; function source(){++calls;return {key:'x',x:4,rest:5}}
         const {key,[key]:v,...r}=source();
         let a=[,2,3];let [x=(a.length=1),y=8,...z]=a;
         print(calls,v,r.rest,x,y,z.length)",
        "1 4 5 1 8 0",
    ),
    (
        "function f(){function bump(){return ++x}
           let [x=1, y=bump(),{p=q}={p:4},q=5]=[];
           return x+y+p+q} print(f(),f());
         let log='';for(let [i, j=(()=>i+1)()] of [[1],[2]])log+=i+j;print(log)",
        "13 13\n35",
    ),
    (
        "let a={};let src={a,b:a};let {a:x,...copy}=src;
         for(let i=0;i<1200;i++)({});print(copy.b===x);
         let {[-0]:zero,[true]:yes,[null]:n,[undefined]:u,...r} =
           {0:'zero',true:1,null:2,undefined:3,'00':4};
         print(zero,yes,n,u,Object.keys(r).join(','))",
        "true\nzero 1 2 3 00",
    ),
    (
        "let a=[1,2]; Object.setPrototypeOf(a,null);
         try{let [x]=a}catch(e){print(e.name)}
         let {0:x,length:n,...r}=a;print(x,n,r[1]);",
        "TypeError\n1 2 2",
    ),
    (
        "const first=4, {a:[x,,{p:y=first+x}={},...tail], b=null, ...o} =
            {a:[1,2,undefined,,8],c:6}, sum=()=>y+o.c;
         print(first,x,y,b,tail.length,0 in tail,tail[1],sum())",
        "4 1 5 null 2 true 8 11",
    ),
    (
        "let calls=0; function make(){calls++;return [false,null,0,'',undefined]}
         function fallback(){return ++calls}
         let [a=fallback(), b=fallback(), c=fallback(), d=fallback(), e=fallback(), f=e+1]=make();
         print(a,b,c,d.length,e,f,calls)",
        "false null 0 0 2 3 2",
    ),
    (
        "let a=[], b=[,]; let [x=(a[1]=7), y, ...r]=a;
         let [p=(b[1]=3), q, ...s]=b;
         print(x,y,r.length,p,q,s.length)",
        "7 undefined 0 3 3 0",
    ),
    (
        "let a=[1,2,3], original=a; var [x, y, ...r]=a;
         a[2]=10;var [m,...[n,...more]]=original;
         var [l,...{length:count}]=original;
         print(x,y,r[0],m,n,more[0],l,count)",
        "1 2 3 1 2 10 1 2",
    ),
    (
        r"let s='a\ud83d\ude00b\ud800'; let [a,b,...tail]=s;
          let {length,0:c,...chars}=s;
          print(a,b.length,tail.length,tail[0],tail[1].length,length,c,Object.keys(chars).join(','))",
        "a 2 2 b 1 5 a 1,2,3,4",
    ),
    (
        "let o={0:'zero',1:'one','01':3,x:4,y:5}; let k=0;
         let {[k++]:a, [k++]:b, [k= 'x']:x, x:again, ...rest}=o;
         print(k,a,b,x,again,Object.keys(rest).join(','),rest['01'])",
        "x zero one 4 4 01,y 3",
    ),
    (
        "let log='';function key(x){log+=x;return x}
         function init(o){log+='i'; delete o.b;o.z=7;return 2}
         let o={b:1,c:5};let {[key('a')]:a=init(o),[key('b')]:b=a,...r}=o;
         print(log,a,b,Object.keys(r).join(','),r.z)",
        "aib 2 2 c,z 7",
    ),
    (
        "let o={__proto__:{inherited:9},['__proto__']:4,x:2};
         Object.defineProperty(o,'hidden',{value:3});
         Object.defineProperty(o,'locked',{value:5,enumerable:true});
         let {inherited:a,hidden:b,...r}=o;
         let d=Object.getOwnPropertyDescriptor(r,'locked');r.locked++;
         print(a,b,r.__proto__,Object.keys(r).join(','),r.locked,d.writable,d.configurable)",
        "9 3 4 __proto__,x,locked 6 true true",
    ),
    (
        "let a=[,1,,3];a.extra=5;let {1:x, ...o}=a;
         let proto=[];proto[0]=7;Object.setPrototypeOf(a,proto);
         let [y,...r]=a;
         print(x,Array.isArray(o),Object.keys(o).join(','),y,r.length,1 in r,r[1])",
        "1 false 3,extra 7 3 true undefined",
    ),
    (
        "function f(x){print(a,b,x); if(false){var {b}=null}
         var [a,x,a]=[1,2,3];try{throw 9}catch(a){var [a,b]=[4,5];print(a,b)}
         print(a,b,x)} f(0)",
        "undefined undefined 0\n4 5\n3 5 2",
    ),
    (
        "function run(){function read(){return x+y}
           try{read()}catch(e){print(e.name)}
           let [x,y=(()=>x+2)()]=[3]; const {z=read()}={};
           x=9;print(z,read());try{z=0}catch(e){print(e.name)}}
         run()",
        "ReferenceError\n8 14\nTypeError",
    ),
    (
        "try{let [x=y,y]=[]}catch(e){print(e.name)}
         try{let {x=x}={}}catch(e){print(e.name)}
         try{const {[x]:x}={}}catch(e){print(e.name)}
         let src=[[1]];try{for(let [src] of src){}}catch(e){print(e.name)}
         try{for(let el of [[1],[]]){let [x=x]=el;print(x)}}catch(e){print(e.name)}",
        "ReferenceError\nReferenceError\nReferenceError\nReferenceError\n1\nReferenceError",
    ),
    // The pinned JSC carries header slots into the next iteration.
    (
        "try{for(let [x=y,y=2] of [[]])print(x)}catch(e){print(e.name)}
         for(let [x=y,y=2] of [[1],[]]){print(x,y);y=4}",
        "ReferenceError\n1 2\n4 2",
    ),
    (
        "let n=0;for(let {x:i}={x:1}, [stop]=[4];i<stop;++i)n+=i;
         let text='';for(const [x,{y=2}={},...r] of [[1],[2,{y:3},5],[4],[5]]) {
           if(x===1)continue;if(x===4)break;text+=x+y+r[0]
         }
         for(var {0:first,length:len,...chars} in {ab:1,cd:2}) text+=first+chars[1];
         print(n,text,first,len)",
        "6 10abcd c 2",
    ),
    (
        "let out='';for(let [a,b='!'] in {foo:1,x:2})out+=a+b;
         for (const [a,b=3] of [[1,2],[4],[5,6]])out+=a+b;
         for(var [z] of []){} print(out,z)",
        "fox!3711 undefined",
    ),
    (
        "function fail(){throw 77} var c=0;
         try{for(var [x,y=fail()] of [[1,2],[3]])++c}catch(e){print(e,x,y,c)}
         try{var {p,q=fail(),r}={p:1,r:4}}catch(e){print(p,q,r,e)}",
        "77 3 2 1\n1 undefined undefined 77",
    ),
    (
        "let k=0;try{let {[k++]:x}=null}catch(e){print(e.name,k)}
         try{let {}=undefined}catch(e){print(e.message)}
         try{const {a:x}=null}catch(e){print(e.message)}
         try{let []={length:1,0:2}}catch(e){print(e.name)}
         try{let [x]=null}catch(e){print(e.name)}
         let {x=7,...rest}=42; print(x,Object.keys(rest).length)",
        "TypeError 0\nCannot destructure null or undefined value\nCannot destructure property 'a' from null or undefined value\nTypeError\nTypeError\n7 0",
    ),
    (
        "let a=[1,2];let s='';for(const [x,...r] of [a,a]) {
           r[0]++;s+=r[0];a[1]++}
         let obj={a:{n:1}};let {...one}=obj;let {...two}=obj;
         print(s,one===two,one.a===two.a);",
        "34 false true",
    ),
];

#[test]
fn patterns_on_vm() {
    for &(source, expected) in CASES {
        let mut lines = Vec::new();
        script(source)
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}

#[test]
fn wide_slots_and_nested_rest() {
    let elements = (0..300)
        .map(|i| format!("a{i}={i}"))
        .collect::<Vec<_>>()
        .join(",");
    let code = script(&format!(
        "let [{elements}, ...[last=a299]]= []; const {{x=last,...r}}={{y:2}}; x+r.y"
    ));
    assert_eq!(code.execute_value(10000).unwrap().to_number(), 301.);
    let depth = 50;
    let source = format!(
        "let {}x{}={}9{};x",
        "[".repeat(depth),
        "]".repeat(depth),
        "[".repeat(depth),
        "]".repeat(depth)
    );
    assert_eq!(script(&source).execute_value(2000).unwrap().to_number(), 9.);
}

#[test]
fn bounded_rest_and_sparse_sources() {
    let code = script("let a=[];a[4294967294]=3; let [x=7]=a;let {...obj}=a;x+obj[4294967294]");
    assert_eq!(code.execute_value(200).unwrap().to_number(), 10.);
    for source in [
        "let a=[];a.length=4294967295;let [...tail]=a;",
        "let {...o}='abcdefghijklmnopqrstuvwxyz';",
    ] {
        assert!(
            matches!(
                script(source).execute_value(100),
                Err(Error::BudgetExceeded(_))
            ),
            "{source}"
        );
    }
}

#[test]
fn unsupported_protocols_do_not_fall_back_to_plain_data() {
    // A malformed iterator fails when destructuring tries to call next.
    for source in [
        "function f([a]){return a} f({[Symbol.iterator](){return {}}})",
        "let [a]={[Symbol.iterator](){return {}}}",
    ] {
        assert!(
            matches!(script(source).execute_value(1000), Err(Error::Thrown{value,..}) if value.to_string().starts_with("TypeError:")),
            "{source}"
        );
    }
    let descriptor = script("let o={};Object.defineProperty(o,'x',{get:undefined});let {x}=o;x");
    assert!(
        descriptor
            .execute_value(100)
            .unwrap()
            .as_scalar()
            .unwrap()
            .is_undefined()
    );
    let key = script("let k={};let {[k]:v,...r}={};v");
    assert!(
        key.execute_value(100)
            .unwrap()
            .as_scalar()
            .unwrap()
            .is_undefined()
    );
    let abrupt = script("let k={toString(){throw 42}}; let {[k]:v,...r}={}");
    assert!(
        matches!(abrupt.execute_value(1000), Err(Error::Thrown { value, .. }) if value.to_number() == 42.)
    );
}

fn compare(args: &[&OsStr]) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let run = |bin: &OsStr| {
        let out = Command::new("timeout")
            .arg("30s")
            .arg(bin)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{bin:?} {args:?}\n{out:?}"
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        run(env!("CARGO_BIN_EXE_jsc").as_ref()),
        run(&native),
        "{args:?}"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_destructuring() {
    for &(source, _) in CASES {
        compare(&["-e".as_ref(), source.as_ref()]);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_object_rest() {
    let stress = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress");
    for name in [
        "object-rest-computed-inlined.js",
        "object-rest-computed-inlined-numbers.js",
    ] {
        compare(&[stress.join(name).as_os_str()]);
    }
}
