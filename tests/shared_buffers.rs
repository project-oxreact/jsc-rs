// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::compile,
    interpreter::{Error, RuntimeValue},
};
use std::process::Command;

fn output(source: &str, budget: usize) -> String {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(budget, |args| {
            assert!(lines.len() < 64);
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| {
            if let Error::Thrown {
                value: RuntimeValue::Object(o),
                offset,
            } = &e
            {
                let get = |key: &str| {
                    o.get(&key.encode_utf16().collect::<Vec<_>>())
                        .unwrap()
                        .to_string()
                };
                panic!("{lines:?} {offset} {} {}", get("name"), get("message"));
            }
            panic!("{lines:?} {e:?}")
        });
    lines.join("\n")
}

fn compare(source: &str, budget: usize) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    let native = Command::new("timeout")
        .arg("20s")
        .arg(shell)
        .arg("-e")
        .arg(source)
        .output()
        .unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(
        output(source, budget),
        String::from_utf8(native.stdout).unwrap().trim_end(),
        "{source}"
    );
}

const BUDGET: usize = 500_000;
type Case = (&'static str, &'static str);
fn check(cases: &[Case]) {
    for &(source, expected) in cases {
        assert_eq!(output(source, BUDGET), expected, "{source}");
    }
}
fn live(cases: &[Case]) {
    for &(source, _) in cases {
        compare(source, BUDGET);
    }
}

const BUFFERS: &[Case] = &[
    (
        r#"let b=new SharedArrayBuffer(5,{maxByteLength:10}),a=new Uint16Array(b,2),d=new DataView(b,1),fixed=new Uint8Array(b,1,2);
d.setUint16(1,513,true);print(a.length,a[0],d.byteLength,fixed[1],a.buffer===b,d.buffer===b);gc();b.grow(9);print(a.length,d.byteLength,fixed.length,a[2],ArrayBuffer.isView(d));a[1]=42;print(d.getUint16(3,true));"#,
        "1 513 4 1 true true\n3 8 2 0 true\n42",
    ),
    (
        r#"let S=SharedArrayBuffer,p=S.prototype,b=new S(2),g=new S(1,{maxByteLength:5});
print(S.name,S.length,S[Symbol.species]===S,Object.getPrototypeOf(p)===Object.prototype,p.constructor===S);
print(b instanceof S,b instanceof ArrayBuffer,b.growable,b.byteLength,b.maxByteLength,g.growable,g.maxByteLength);
print(Object.prototype.toString.call(b),String(b),ArrayBuffer.isView(g));
print(typeof g.resize,typeof g.transfer,typeof g.detached,typeof g.resizable);
print(g.grow(3.8),g.byteLength,g.grow(3),g.byteLength)"#,
        "SharedArrayBuffer 1 true true true\ntrue false false 2 2 true 5\n[object SharedArrayBuffer] [object SharedArrayBuffer] false\nundefined undefined undefined undefined\nundefined 3 undefined 3",
    ),
    (
        r#"let log='';let S=SharedArrayBuffer;
let b=new S({valueOf(){log+='l';return 2}},{get maxByteLength(){log+='m';return {valueOf(){log+='v';return 6}}}});
let grow=b.grow;grow.call(b,{valueOf(){log+='g';gc();return 4}});print(log,b.byteLength);
for(let k of ['byteLength','growable','maxByteLength']){let d=Object.getOwnPropertyDescriptor(S.prototype,k);print(d.get.name,d.get.length,d.enumerable,d.configurable,d.set,d.get.call(b));try{d.get.call({})}catch(e){print(e.message)}}
Object.defineProperty(b,'byteLength',{value:20});print(b.byteLength,new Uint8Array(b).length)"#,
        "lmvg 4\nget byteLength 0 false true undefined 4\nReceiver must be SharedArrayBuffer\nget growable 0 false true undefined true\nReceiver must be SharedArrayBuffer\nget maxByteLength 0 false true undefined 6\nReceiver must be SharedArrayBuffer\n20 4",
    ),
    (
        r#"let b=new SharedArrayBuffer(4),g=new SharedArrayBuffer(1,{maxByteLength:4});for(let f of [()=>SharedArrayBuffer(2),()=>new SharedArrayBuffer(-1),()=>new SharedArrayBuffer(3,{maxByteLength:2}),()=>new SharedArrayBuffer(0,{maxByteLength:-1}),()=>b.grow({valueOf(){throw 1}}),()=>g.grow(0),()=>g.grow(-1),()=>g.grow(5),()=>b.grow.call({},5),()=>b.slice.call({},1)])try{print(f())}catch(e){print(String(e))}"#,
        "TypeError: calling ArrayBuffer constructor without new is invalid\nRangeError: length cannot be negative\nRangeError: ArrayBuffer length exceeds maxByteLength option\nRangeError: maxByteLength cannot be negative\nTypeError: SharedArrayBuffer is not growable\nRangeError: grow failed with new byte length 0\nRangeError: newLength cannot be negative\nRangeError: grow failed with new byte length 5\nTypeError: Receiver must be SharedArrayBuffer\nTypeError: Receiver must be SharedArrayBuffer",
    ),
    (
        r#"let b=new SharedArrayBuffer(4,{maxByteLength:8}),v=new Uint8Array(b);v.set([1,2,3,4]);
let log='';b.constructor={get [Symbol.species](){log+='s';return function(n){log+=n;v[1]=9;gc();return new SharedArrayBuffer(n+1)}}};
let out=b.slice({valueOf(){log+='a';b.grow(8);return -3}},{valueOf(){log+='b';return 3}});
print(log,out.byteLength,out.growable,new Uint8Array(out).join(),v.length);
v[1]=1;print(new Uint8Array(out)[0]);"#,
        "abs2 3 false 9,3,0 8\n9",
    ),
    (
        r#"let b=new SharedArrayBuffer(4);for(let ctor of [1,{},ArrayBuffer,function(){return b},function(){return new SharedArrayBuffer(0)},function(){}]){b.constructor={[Symbol.species]:ctor};try{print(b.slice(0).byteLength)}catch(e){print(String(e))}}"#,
        "TypeError: Species construction did not get a valid constructor\nTypeError: Species construction did not get a valid constructor\nTypeError: SharedArrayBuffer.prototype.slice creates non-shared ArrayBuffer\nTypeError: Species construction returns same ArrayBuffer to a receiver\nTypeError: Species construction returns ArrayBuffer which byteLength is less than requested\nTypeError: Species construction does not create ArrayBuffer",
    ),
    (
        r#"let g=createGlobalObject();let S=g.SharedArrayBuffer;let a=new S(3);gc();print(a instanceof S,a instanceof SharedArrayBuffer,a.slice(1) instanceof S);
class B extends SharedArrayBuffer{}let b=new B(3);print(b instanceof B,b instanceof SharedArrayBuffer,b.slice() instanceof B);
let T=SharedArrayBuffer.bind(null,2);print(new T().byteLength);function F(){}print(Object.getPrototypeOf(Reflect.construct(S,[1],F))===F.prototype)"#,
        "true false true\ntrue true true\n2\ntrue",
    ),
];
#[test]
fn buffers() {
    check(BUFFERS)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_buffers() {
    live(BUFFERS)
}

#[test]
fn bounded_allocation_and_reentry() {
    let run = |s: &str, budget| {
        compile(&s.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(budget)
    };
    assert!(matches!(
        run("new SharedArrayBuffer(0,{maxByteLength:16777217})", 10000),
        Err(Error::Unsupported { .. })
    ));
    assert!(matches!(
        run(
            "new SharedArrayBuffer(0,{get maxByteLength(){let n=0;for(let i=0;i<80;i++)n++;return n}})",
            150
        ),
        Err(Error::BudgetExceeded(_))
    ));
}

const VIEWS: &[Case] = &[
    (
        r#"let S=SharedArrayBuffer,A=ArrayBuffer,b=new S(3,{maxByteLength:6}),a=new A(3,{maxByteLength:6});let log='';
let n={valueOf(){log+='n';return 4}};
for(let k of ['resize','transfer','transferToFixedLength','slice'])try{A.prototype[k].call(b,n)}catch(e){print(k,e.message)}
for(let k of ['byteLength','maxByteLength','resizable','detached'])try{Object.getOwnPropertyDescriptor(A.prototype,k).get.call(b)}catch(e){print(k,e.message)}
try{S.prototype.grow.call(a,n)}catch(e){print(e.message)}
print(log.length,b.byteLength,a.byteLength);a.resize(n);print(log,a.byteLength,a.transfer(n).byteLength,a.detached,b.byteLength)"#,
        "resize Receiver must be ArrayBuffer\ntransfer Receiver must be ArrayBuffer\ntransferToFixedLength Receiver must be ArrayBuffer\nslice Receiver must be ArrayBuffer\nbyteLength Receiver must be ArrayBuffer\nmaxByteLength Receiver must be ArrayBuffer\nresizable Receiver must be ArrayBuffer\ndetached Receiver must be ArrayBuffer\nReceiver must be SharedArrayBuffer\n0 3 3\nn 4 4 true 3",
    ),
    (
        r#"let a=new ArrayBuffer(4,{maxByteLength:8}),v=new Uint8Array(a);v.set([1,2,3,4]);let b=a.slice(1,-1);print(b.byteLength,b.resizable,new Uint8Array(b).join());
a.constructor={[Symbol.species]:SharedArrayBuffer};try{a.slice()}catch(e){print(e.message)}
a.constructor={[Symbol.species]:function(n){a.resize(2);return new ArrayBuffer(n)}};print(new Uint8Array(a.slice(1)).join());
a.transfer();try{a.slice()}catch(e){print(e.message)}"#,
        "2 false 2,3\nArrayBuffer.prototype.slice creates SharedArrayBuffer\n2,0,0\nReceiver is detached",
    ),
    (
        r#"let b=new SharedArrayBuffer(4,{maxByteLength:10});let a=new Uint8Array(b),fixed=new Uint8Array(b,1,2);a.set([1,2,3,4]);let t=a.subarray(2),s=a.slice(1),c=new Uint8Array(a);b.grow(8);a.set(fixed,2);print([...a].join(),[...fixed].join(),t.join(),s.join(),c.join(),t.buffer===b,s.buffer instanceof ArrayBuffer);
let i=new BigInt64Array(b);i[0]=-1n;gc();print(a[7],new DataView(b).getUint16(2),i[0]);"#,
        "1,2,2,3,0,0,0,0 2,2 2,3,0,0,0,0 2,3,4 1,2,3,4 true true\n255 65535 -1",
    ),
    (
        r#"let b=new SharedArrayBuffer(1,{maxByteLength:5});let a=new Uint8Array(b);a[0]=23;let v=new DataView(b);
try{b.grow({valueOf(){b.grow(4);gc();return 3}})}catch(e){print(e.message)}print(b.byteLength,a.length,v.byteLength,a[0],a[3]);let C=SharedArrayBuffer;SharedArrayBuffer=null;b.constructor=undefined;let c=b.slice();print(c instanceof C,c.byteLength,c.growable)"#,
        "grow failed with new byte length 3\n4 4 4 23 0\ntrue 4 false",
    ),
];
#[test]
fn views_and_brand_checks() {
    check(VIEWS)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_views_and_brand_checks() {
    live(VIEWS)
}

#[test]
fn views_keep_the_buffer_alive_and_dead_reservations_are_reclaimed() {
    let source = "function make(){let b=new SharedArrayBuffer(1,{maxByteLength:16777216});return new Uint8Array(b)}let v=make();v[0]=17;for(let i=0;i<10;i++){make();gc()}v.buffer.grow(2);print(v[0],v.length,v[1])";
    assert_eq!(output(source, BUDGET), "17 2 0");
}

const ATOMIC: &[Case] = &[
    (
        r#"let A=Atomics;print(Object.prototype.toString.call(A),Object.keys(A).length,typeof A.wait,typeof A.waitAsync,A.pause.length);
let a=new Int8Array(new SharedArrayBuffer(4),1,2),u=new Uint8Array(a.buffer);
let add=A.add,store=A.store.bind(null,a);print(add.name,add.length,A.compareExchange.length,A.load.length);print(store(0,255.9),add(a,0,3),u.join());print(A.compareExchange(a,0,258,-2),A.compareExchange(a,0,1,7),a[0]);
print(A.and(a,0,15),A.or(a,0,16),A.xor(a,0,3),A.sub(a,0,4),A.exchange(a,0,128),A.load(a,0));"#,
        "[object Atomics] 0 function function 0\nadd 3 4 2\n255 -1 0,2,0,0\n2 -2 -2\n-2 14 30 29 25 -128",
    ),
    (
        r#"let b=new SharedArrayBuffer(16),s=new BigInt64Array(b),u=new BigUint64Array(b);
let x=1n<<70n;print(Atomics.store(s,1,x-1n),Atomics.load(u,1),Atomics.add(s,1,'2'),s[1]);print(Atomics.compareExchange(u,1,x+1n,-1n),Atomics.sub(s,1,true),s[1]);
for(let v of [1,'bad',null,Symbol()])try{Atomics.store(s,0,v)}catch(e){print(e.name)}
try{Atomics.store(new Int32Array(1),0,1n)}catch(e){print(e.name)}"#,
        "1180591620717411303423 18446744073709551615 -1 1\n1 -1 -2\nTypeError\nSyntaxError\nTypeError\nTypeError\nTypeError",
    ),
    (
        r#"let a=new Uint8Array(2);for(let i of [-1,Infinity,9007199254740992,NaN,1n,Symbol()])try{print(Atomics.load(a,i))}catch(e){print(String(e))}
for(let x of [257.5,NaN,Infinity,-0,-1n])try{let v=Atomics.store(a,0,x);print(v,Object.is(v,-0),a[0])}catch(e){print(String(e))}
for(let x of [1,2,4,8,8.1,3,2**32+4])print(Atomics.isLockFree(x))"#,
        "RangeError: accessIndex cannot be negative\nRangeError: accessIndex larger than (2 ** 53) - 1\nRangeError: accessIndex larger than (2 ** 53) - 1\n0\nTypeError: Conversion from 'BigInt' to 'number' is not allowed.\nTypeError: Cannot convert a symbol to a number\n257 false 1\n0 false 0\nInfinity false 0\n0 false 0\nTypeError: Conversion from 'BigInt' to 'number' is not allowed.\ntrue\ntrue\ntrue\ntrue\ntrue\nfalse\nfalse",
    ),
    (
        r#"let b=new ArrayBuffer(4,{maxByteLength:8}),a=new Uint8Array(b);for(let f of [()=>Atomics.load(a,{valueOf(){b.resize(8);return 5}}),()=>Atomics.add(a,0,{valueOf(){b.resize(0);return 7}}),()=>Atomics.load(a,0),()=>{b.transfer();return Atomics.load(a,0)}])try{print(f())}catch(e){print(String(e))}"#,
        "RangeError: Access index out of bounds for atomic access.\nTypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds\nRangeError: Access index out of bounds for atomic access.\nTypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    ),
    (
        r#"let b=new SharedArrayBuffer(4,{maxByteLength:8}),a=new Int32Array(b),log='';
let index={valueOf(){log+='i';b.grow(8);return 1}},x={valueOf(){log+='x';gc();return Atomics.exchange(a,1,12)}},y={[Symbol.toPrimitive](h){log+=h;return 7}};
try{Atomics.compareExchange(a,index,x,y)}catch(e){print(e.name,log)}
print(Atomics.compareExchange(a,1,x,y),a[1],log);try{Atomics.compareExchange(a,1,Symbol(),y)}catch(e){print(e.name,log)}
let g=createGlobalObject();print(Reflect.apply(g.Atomics.add,null,[a,1,1]),a[1]);try{g.Atomics.load([],0)}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}"#,
        "RangeError i\n12 12 ixnumber\nTypeError ixnumber\n12 13\ntrue false",
    ),
    (
        r#"for(let a of [null,new Uint32Array(1),new Int32Array(1),new Int32Array(new SharedArrayBuffer(4)),new BigInt64Array(1)])try{print(Atomics.notify(a,0,{valueOf(){print('count');return -3}}))}catch(e){print(String(e))}
for(let v of [undefined,null,-1,1,1.4,Infinity,'1',{},1n])try{print(Atomics.pause(v))}catch(e){print(e.name)}"#,
        "TypeError: Argument needs to be a typed array.\nTypeError: Typed array argument must be an Int32Array or BigInt64Array.\ncount\n0\ncount\n0\ncount\n0\nundefined\nTypeError\nundefined\nundefined\nTypeError\nTypeError\nTypeError\nTypeError\nTypeError",
    ),
];
#[test]
fn atomic_operations() {
    check(ATOMIC)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_atomic_operations() {
    live(ATOMIC);
    compare(
        r#"for(let C of [Int8Array,Uint8Array,Int16Array,Uint16Array,Int32Array,Uint32Array,BigInt64Array,BigUint64Array]){
        let a=new C(new SharedArrayBuffer(16),8,1);let big=C.BYTES_PER_ELEMENT===8;
        let x=big?18446744073709551615n:4294967295,y=big?3n:3;
        print(C.name,Atomics.store(a,0,x),Atomics.add(a,0,y),Atomics.sub(a,0,y),Atomics.and(a,0,y),Atomics.or(a,0,x),Atomics.xor(a,0,y),Atomics.exchange(a,0,x),Atomics.compareExchange(a,0,x,y),Atomics.load(a,0));
    }
    for(let bad of [new Float64Array(1),new Uint8ClampedArray(1),new DataView(new ArrayBuffer(1)),new Proxy({},{get(){throw 42}})])try{Atomics.load(bad,0)}catch(e){print(e.message)}"#,
        BUDGET,
    );
}

#[test]
fn waiting_is_explicitly_unsupported() {
    for source in ["Atomics.wait()", "Atomics.waitAsync()"] {
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(matches!(
            code.execute_value(10000),
            Err(Error::Unsupported {
                opcode: "Atomics waiting",
                ..
            })
        ));
    }
}

fn stress(name: &str) {
    let path = std::path::PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE").expect("set pinned WEBKIT_SOURCE"),
    )
    .join("JSTests/stress")
    .join(name);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{path:?}: {error}"))
        .replace("testLoopCount", "2");
    assert!(source.len() < 10000);
    compare(&source, 3_000_000)
}

#[test]
#[ignore = "requires pinned WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn live_pinned_atomics() {
    stress("SharedArrayBuffer-opt.js")
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_buffers_and_atomics() {
    for &(source, expected) in BUFFERS.iter().chain(VIEWS).chain(ATOMIC).chain(WASM) {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut lines = Vec::new();
        jsc_rs::baseline::execute_script_with_baseline_and_output(&script, BUDGET, |args| {
            assert!(lines.len() < 64);
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{source} {e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}

#[test]
#[ignore = "requires pinned WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn live_pinned_spread() {
    stress("spread-typed-array.js")
}

#[test]
fn a_shared_view_can_inherit_a_custom_iterator() {
    check(&[(
        r#"let a=new Uint8Array(new SharedArrayBuffer(2));a[0]=3;Object.setPrototypeOf(a,{__proto__:Uint8Array.prototype,*[Symbol.iterator](){yield this[0]+1}});gc();print([...a].join(),a.length,a[0])"#,
        "4 2 3",
    )]);
}

const WASM: &[Case] = &[
    (
        r#"let m=new WebAssembly.Memory({initial:1,maximum:3,shared:true}),a=m.buffer,r=m.toResizableBuffer();
function dump(b){print(b===m.buffer,b===a,b===r,b.byteLength,b.maxByteLength,b.growable,Object.isFrozen(b))}
dump(a);dump(r);for(let n of [65537,131072,262144])try{print(r.grow(n))}catch(e){print(String(e))}dump(r);let b=m.toFixedLengthBuffer();dump(b);dump(r);print(m.grow(1));dump(b);dump(m.buffer);dump(r);print(m.toResizableBuffer()===r)"#,
        "false true false 65536 65536 false true\ntrue false true 65536 196608 true true\nRangeError: grow failed with new byte length 65537\nundefined\nRangeError: grow failed with new byte length 262144\ntrue false true 131072 196608 true true\ntrue false false 131072 131072 false true\nfalse false true 131072 196608 true true\n2\nfalse false false 131072 131072 false true\ntrue false false 196608 196608 false true\nfalse false true 196608 196608 true true\nfalse",
    ),
    (
        r#"let m=new WebAssembly.Memory({initial:0,maximum:3,shared:true}),f=m.buffer;print(f===m.toFixedLengthBuffer());let r=m.toResizableBuffer();print(m.buffer===r,r===m.toResizableBuffer(),f===m.toFixedLengthBuffer());let f2=m.buffer;print(f===f2);m.grow(0);print(f2===m.buffer);let r2=m.toResizableBuffer();print(r===r2);m.grow(1);print(m.buffer===r2,r.byteLength,r2.byteLength);try{r.grow(0)}catch(e){print(String(e))}"#,
        "true\ntrue true false\nfalse\ntrue\nfalse\ntrue 65536 65536\nRangeError: grow failed with new byte length 0",
    ),
    (
        r#"function make(){let m=new WebAssembly.Memory({initial:1,maximum:2,shared:true});let b=m.buffer,a=new Int32Array(b);a[0]=15;m.grow(1);let c=m.buffer;print(b!==c,c instanceof SharedArrayBuffer,Object.getOwnPropertySymbols(b).length,Reflect.ownKeys(c).length);return [a,new Int32Array(c)]}
let [a,b]=make();gc();print(a.length,b.length,Atomics.add(a,0,1),b[0],b[16384],a[16384]);let s=b.buffer.slice(0,4);print(Object.isFrozen(s),new Int32Array(s)[0])"#,
        "true true 0 0\n16384 32768 15 16 0 undefined\nfalse 16",
    ),
    // Export a shared memory, a page grower and a function exchanging
    // the first i32 through ordinary WebAssembly loads and stores.
    (
        r#"let code=new Uint8Array([0,97,115,109,1,0,0,0,1,6,1,96,1,127,1,127,3,3,2,0,0,5,4,1,3,1,3,7,13,3,1,109,2,0,1,103,0,0,1,115,0,1,10,23,2,6,0,32,0,64,0,11,14,0,65,0,40,2,0,65,0,32,0,54,2,0,11]);
let e=new WebAssembly.Instance(new WebAssembly.Module(code)).exports;let a=new Int32Array(e.m.buffer);Atomics.store(a,0,17);print(e.s(33),a[0],e.g(1),e.m.buffer.byteLength,a.length);let r=e.m.toResizableBuffer();gc();print(e.g(1),r.byteLength,a[0],e.s(29),a[0]);"#,
        "17 33 1 131072 16384\n2 196608 33 33 29",
    ),
    (
        r#"function mod(flag){return new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,2,9,1,1,101,1,109,2,flag,1,3,7,5,1,1,109,2,0]))}
for(let shared of [true,false]){let m=new WebAssembly.Memory({initial:1,maximum:2,shared});for(let flag of [3,1])try{let i=new WebAssembly.Instance(mod(flag),{e:{m}});print(i.exports.m===m,i.exports.m.buffer instanceof SharedArrayBuffer)}catch(e){print(e.name)}}print(WebAssembly.validate(new Uint8Array([0,97,115,109,1,0,0,0,5,3,1,2,1])))"#,
        "true true\nLinkError\nLinkError\ntrue false\nfalse",
    ),
];
#[test]
fn shared_memory() {
    check(WASM)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_shared_memory() {
    live(WASM)
}
