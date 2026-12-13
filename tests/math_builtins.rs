// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::values::ValueBits as Word;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(100_000).unwrap()
}

#[test]
fn math_constants_have_reference_values() {
    for (name, expected) in [
        ("E", 1.0_f64.exp()),
        ("LN2", 2.0_f64.ln()),
        ("LN10", 10.0_f64.ln()),
        ("LOG2E", 1.0_f64.exp().log2()),
        ("LOG10E", 1.0_f64.exp().log10()),
        ("PI", std::f64::consts::PI),
        ("SQRT1_2", 0.5_f64.sqrt()),
        ("SQRT2", 2.0_f64.sqrt()),
    ] {
        assert_eq!(
            value(&format!("Math.{name}")).to_number().to_bits(),
            expected.to_bits(),
            "{name}"
        );
    }
    assert_eq!(
        value("Math['LN2']").to_number().to_bits(),
        2.0_f64.ln().to_bits()
    );
}

#[test]
fn math_rounding_and_missing_operations() {
    assert_eq!(
        script(
            r"
            Math.fround(1.1) === 1.100000023841858 &&
                Math.f16round(1.1) === 1.099609375 &&
                Math.f16round(65504) === 65504 &&
                Math.f16round(65520) === Infinity &&
                Math.f16round(-65520) === -Infinity &&
                Object.is(Math.f16round(-0), -0) &&
                1 / Math.fround(-0) === -Infinity
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            Math.hypot() === 0 && Math.hypot(-3) === 3 &&
                Math.hypot(3, 4) === 5 && Math.hypot(1, 2, 2) === 3 && Math.hypot(1, 2, 2, 4) === 5 &&
                Math.hypot(Infinity, NaN) === Infinity &&
                isNaN(Math.hypot(NaN, 3)) &&
                Math.cbrt(27) === 3 && Math.cbrt(-8) === -2
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn math_exp_log_trig_and_signed_edges() {
    assert_eq!(
        script(
            r"
            Math.exp(0) === 1 && Math.log(1) === 0 &&
                Math.log2(8) === 3 && Math.log10(1000) === 3 &&
                Math.expm1(0) === 0 && Math.log1p(0) === 0 &&
                Math.sin(0) === 0 && Math.cos(0) === 1 &&
                Math.tan(0) === 0 && Math.asin(0) === 0 &&
                Math.acos(1) === 0 && Math.atan(0) === 0 &&
                Math.atan2(0, -1) === Math.PI &&
                Math.sinh(0) === 0 && Math.cosh(0) === 1 &&
                Math.tanh(0) === 0 && Math.asinh(0) === 0 &&
                Math.acosh(1) === 0 && Math.atanh(0) === 0
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            isNaN(Math.sin(NaN)) && isNaN(Math.exp(NaN)) &&
                isNaN(Math.log(-1)) && isNaN(Math.sqrt(-1)) &&
                isNaN(Math.sign(NaN)) &&
                1 / Math.sign(-0) === -Infinity &&
                1 / Math.trunc(-0.5) === -Infinity &&
                Math.atan2(0, 0) === 0 && Math.atan2(-0, -1) === -Math.PI
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn math_is_shadowable() {
    assert_eq!(
        value("var Math = {PI: 3, abs: 'local'}; Math.PI + ':' + Math.abs")
            .as_utf16()
            .unwrap(),
        "3:local".encode_utf16().collect::<Vec<_>>()
    );
}

#[test]
fn math_min_max_convert_arguments_left_to_right() {
    // No arguments, single argument, signed zero and NaN propagation.
    assert_eq!(value("Math.min()").to_number(), f64::INFINITY);
    assert_eq!(value("Math.max()").to_number(), f64::NEG_INFINITY);
    assert_eq!(value("1/Math.min(-0)").to_number(), f64::NEG_INFINITY);
    assert_eq!(value("1/Math.max(0)").to_number(), f64::INFINITY);
    assert_eq!(value("1/Math.min(-0,0)").to_number(), f64::NEG_INFINITY);
    assert_eq!(value("1/Math.max(-0,0)").to_number(), f64::INFINITY);
    assert_eq!(value("1/Math.min(0,-0)").to_number(), f64::NEG_INFINITY);
    assert_eq!(value("1/Math.max(0,-0)").to_number(), f64::INFINITY);
    assert!(value("isNaN(Math.min(1,NaN,3))").truthy());
    assert!(value("isNaN(Math.max(1,NaN,3))").truthy());
    assert!(value("isNaN(Math.min(NaN,1))").truthy());
    assert_eq!(value("Math.min(3,1,2)").to_number(), 1.0);
    assert_eq!(value("Math.max(3,1,2)").to_number(), 3.0);
    // Primitive coercions: strings, booleans, null, undefined.
    assert_eq!(value(r#"Math.min("5","2")"#).to_number(), 2.0);
    assert_eq!(value(r#"Math.max("5","2")"#).to_number(), 5.0);
    assert_eq!(value("Math.min(true,false)").to_number(), 0.0);
    assert_eq!(value("Math.min(null,1)").to_number(), 0.0);
    assert!(value("isNaN(Math.max(undefined,1))").truthy());
    // BigInt and Symbol throw the pinned TypeErrors.
    let bigint = value("try{Math.min(1n,2)}catch(e){e.name+'|'+e.message}");
    assert_eq!(
        bigint.as_utf16().unwrap(),
        "TypeError|Conversion from 'BigInt' to 'number' is not allowed."
            .encode_utf16()
            .collect::<Vec<_>>()
    );
    let symbol = value("try{Math.max(Symbol(),1)}catch(e){e.name+'|'+e.message}");
    assert_eq!(
        symbol.as_utf16().unwrap(),
        "TypeError|Cannot convert a symbol to a number"
            .encode_utf16()
            .collect::<Vec<_>>()
    );
    // Evaluation order is observable, and continues after a NaN.
    assert_eq!(
        value(
            "let order='';\
             function obj(v){ return { valueOf(){ order+='v'+v; return v; } }; }\
             Math.min(obj(5),obj(2),obj(9)); order"
        )
        .as_utf16()
        .unwrap(),
        "v5v2v9".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(
        value(
            "let seen='';\
             function track(v){ return { valueOf(){ seen+=v+','; return v; } }; }\
             Math.max(NaN,track(7),track(3)); seen"
        )
        .as_utf16()
        .unwrap(),
        "7,3,".encode_utf16().collect::<Vec<_>>()
    );
    // A throwing valueOf unwinds with its own error.
    let thrown = value(
        "function bad(){ return { valueOf(){ throw new RangeError('boom'); } }; }\
         try{ Math.min(1,bad(),3) }catch(e){ e.name+':'+e.message }",
    );
    assert_eq!(
        thrown.as_utf16().unwrap(),
        "RangeError:boom".encode_utf16().collect::<Vec<_>>()
    );
    // Date converts to its time value; arrays to their joined string.
    assert_eq!(value("Math.min(new Date(5),10)").to_number(), 5.0);
    assert_eq!(value("Math.max([3],[1])").to_number(), 3.0);
}

#[test]
fn math_min_max_extracted_calls_convert_in_vm_frames() {
    // An extracted `Math.min`/`Math.max` (local binding, computed member,
    // indirect call) goes through the generic call path, so observable
    // conversions still run per argument.
    assert_eq!(value("let f=Math.min; f(3,1)").to_number(), 1.0);
    assert_eq!(value("Math['max'](3,1)").to_number(), 3.0);
    assert_eq!(value("(0,Math.min)(3,1)").to_number(), 1.0);
    assert_eq!(value("Math.min(...[3,1])").to_number(), 1.0);
    assert_eq!(value("let f=Math.min; f(new Date(5),10)").to_number(), 5.0);
    assert_eq!(value("let f=Math.max; f([3],[1])").to_number(), 3.0);
    let bigint = value("let f=Math.min; try{f(1n,2)}catch(e){e.name+'|'+e.message}");
    assert_eq!(
        bigint.as_utf16().unwrap(),
        "TypeError|Conversion from 'BigInt' to 'number' is not allowed."
            .encode_utf16()
            .collect::<Vec<_>>()
    );
    let order = value(
        "let f=Math.min; let order='';\
         function obj(v){ return { valueOf(){ order+='v'+v; return v; } }; }\
         f(obj(5),obj(2),obj(9)); order",
    );
    assert_eq!(
        order.as_utf16().unwrap(),
        "v5v2v9".encode_utf16().collect::<Vec<_>>()
    );
    // `new` on the intrinsic is a TypeError, as natively.
    let constructed = value("try{new Math.min([1])}catch(e){e.name}");
    assert_eq!(
        constructed.as_utf16().unwrap(),
        "TypeError".encode_utf16().collect::<Vec<_>>()
    );
}

#[test]
fn math_min_max_call_apply_realms_proxies_and_hooks() {
    // call / apply including sparse arrays, array-likes, and Proxy argument lists.
    assert_eq!(
        script(
            r#"
            Math.min.call(null, 5, 2, 8) === 2 &&
                Math.max.call(undefined, -3, -1, -7) === -1 &&
                Math.min.apply(null, [5, 2, 8]) === 2 &&
                Math.max.apply(null, { length: 3, 0: 4, 1: 9, 2: 1 }) === 9 &&
                Number.isNaN(Math.min.apply(null, [3, , 1])) &&
                Number.isNaN(Math.max.apply(null, { length: 2, 0: 3 }))
            "#
        )
        .execute(100_000),
        Ok(Word::TRUE)
    );

    // Proxy argument list to apply observes length and indexed gets in order.
    assert_eq!(
        value(
            r#"
            let log = [];
            let pArgs = new Proxy([5, 2, 8], {
                get(t, k, r) { log.push(String(k)); return Reflect.get(t, k, r); }
            });
            let out = Math.min.apply(null, pArgs);
            out + "|" + log.join(",")
            "#
        )
        .as_utf16()
        .unwrap(),
        "2|length,0,1,2".encode_utf16().collect::<Vec<_>>()
    );

    // Proxy-wrapped Math methods, Proxy-wrapped Math namespace, Proxy arguments,
    // and revoked Proxy arguments.
    assert_eq!(
        value(
            r#"
            let log = [];
            let pMin = new Proxy(Math.min, {});
            let pMax = new Proxy(Math.max, {
                apply(t, th, a) { log.push("trap:" + a.length); return Reflect.apply(t, th, a); }
            });
            let pMath = new Proxy(Math, {
                get(t, k, r) { log.push("m:" + String(k)); return Reflect.get(t, k, r); }
            });
            let pArg = new Proxy({ valueOf() { log.push("val"); return 4; } }, {
                get(t, k, r) { log.push("a:" + String(k)); return Reflect.get(t, k, r); }
            });
            let a = pMin(9, pArg);
            let b = pMax(1, 7);
            let c = pMath.min(6, 3);
            let rev = Proxy.revocable({}, {});
            rev.revoke();
            let revErr = "";
            try { Math.max(1, rev.proxy); } catch (e) { revErr = e.name; }
            a + "," + b + "," + c + "," + revErr + "|" + log.join(",")
            "#
        )
        .as_utf16()
        .unwrap(),
        "4,7,3,TypeError|a:Symbol(Symbol.toPrimitive),a:valueOf,val,trap:2,m:min"
            .encode_utf16()
            .collect::<Vec<_>>()
    );

    // Symbol.toPrimitive receives "number" hint, rejects non-callable or object
    // results, and OrdinaryToPrimitive falls back from valueOf to toString.
    assert_eq!(
        value(
            r#"
            let hints = [];
            let prim = { [Symbol.toPrimitive](h) { hints.push(h); return "2"; } };
            let fallback = { valueOf() { return {}; }, toString() { return "5"; } };
            let r1 = Math.min(prim, fallback);
            let e1 = "", e2 = "", e3 = "";
            try { Math.min({ [Symbol.toPrimitive]: 42 }); } catch (e) { e1 = e.name; }
            try { Math.max({ [Symbol.toPrimitive]() { return {}; } }); } catch (e) { e2 = e.name; }
            try { Math.min({ valueOf() { return {}; }, toString() { return {}; } }); } catch (e) { e3 = e.name; }
            r1 + "|" + hints.join(",") + "|" + e1 + "," + e2 + "," + e3
            "#
        )
        .as_utf16()
        .unwrap(),
        "2|number|TypeError,TypeError,TypeError"
            .encode_utf16()
            .collect::<Vec<_>>()
    );

    // Ordering: exceptions unwind before subsequent hooks, and hooks still run
    // after NaN or Infinity.
    assert_eq!(
        value(
            r#"
            let seen = [];
            let track = v => ({ valueOf() { seen.push(v); return v; } });
            let bomb = { valueOf() { seen.push("bomb"); throw new RangeError("stop"); } };
            let e1 = "", e2 = "";
            try { Math.min(NaN, track(1), bomb, track(2)); } catch (e) { e1 = e.name; }
            try { Math.max(Infinity, 1n, bomb); } catch (e) { e2 = e.name; }
            e1 + "," + e2 + "|" + seen.join(",")
            "#
        )
        .as_utf16()
        .unwrap(),
        "RangeError,TypeError|1,bomb"
            .encode_utf16()
            .collect::<Vec<_>>()
    );

    // Foreign-realm Math.min / Math.max throw TypeErrors from the callee realm.
    assert_eq!(
        script(
            r#"
            let g = createGlobalObject();
            let ok = true;
            for (let m of ["min", "max"]) {
                for (let bad of [1n, Symbol(), { valueOf() { return 1n; } }, { [Symbol.toPrimitive]() { return {}; } }]) {
                    let caught = null;
                    try { g.Math[m](1, bad); } catch (e) { caught = e; }
                    if (!(caught instanceof g.TypeError) || (caught instanceof TypeError)) ok = false;
                }
            }
            ok
            "#
        )
        .execute(200_000),
        Ok(Word::TRUE)
    );

    // Callee resolves before argument evaluation; hostile Array.prototype hooks
    // must not interfere with the internal numeric_list rest array.
    assert_eq!(
        script(
            r#"
            let origMin = Math.min;
            let resolvedFirst = Math.min(5, (Math.min = () => 99, 2)) === 2;
            Math.min = origMin;
            Object.defineProperty(Array.prototype, 0, {
                set() { throw new Error("proto setter"); },
                configurable: true,
            });
            let origIter = Array.prototype[Symbol.iterator];
            Array.prototype[Symbol.iterator] = () => { throw new Error("iter called"); };
            let ok = resolvedFirst && Math.min(5, 2, 8) === 2 && Math.max(5, 2, 8) === 8;
            Array.prototype[Symbol.iterator] = origIter;
            delete Array.prototype[0];
            ok
            "#
        )
        .execute(100_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn math_min_max_gc_and_budget() {
    // Full and eden collections inside conversion hooks keep remaining args and
    // foreign-realm intrinsics alive.
    assert_eq!(
        script(
            r#"
            let g = createGlobalObject();
            let fMin = g.Math.min;
            let fMax = g.Math.max;
            let count = 0;
            function mk(v) {
                return {
                    valueOf() {
                        gc();
                        edenGC();
                        fullGC();
                        count++;
                        return v;
                    }
                };
            }
            let r1 = Math.min(mk(9), mk(2), mk(7));
            let r2 = Math.max(mk(-5), mk(4), mk(1));
            let r3 = fMin(mk(6), mk(3));
            let r4 = fMax(mk(6), mk(3));
            r1 === 2 && r2 === 4 && r3 === 3 && r4 === 6 && count === 10
            "#
        )
        .execute(200_000),
        Ok(Word::TRUE)
    );

    // Budget exhaustion stops numeric_list conversion cleanly.
    let list_code = script("let a = Array(200).fill(1); Math.min(...a)");
    assert!(matches!(
        list_code.execute(300),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    let hook_code = script("Math.max(1, { valueOf() { while (true) {} } })");
    assert!(matches!(
        hook_code.execute(300),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
}

/// Bounded differential test of `Math.min`/`Math.max` against the pinned
/// native jsc: fixed conversion/evaluation-order cases plus 4096 bounded
/// pseudo-random calls, compared bit-for-bit. Native runs only through the
/// bounded wrapper named by NATIVE_JSC.
#[test]
#[ignore = "requires the NATIVE_JSC shell"]
fn math_min_max_match_native() {
    use std::process::Command;
    let script = r#"
        const f=new Float64Array(1),b=new BigUint64Array(f.buffer);
        function bits(x){if(Number.isNaN(x))return "nan";if(x===Infinity)return "7ff0000000000000";if(x===-Infinity)return "fff0000000000000";if(x===0)return 1/x<0?"8000000000000000":"0";f[0]=x;return b[0].toString(16);}
        function T(name, f){ try { print(name+"="+bits(f())); } catch(e){ print(name+"!"+e.name+":"+e.message); } }
        T("min0", ()=>Math.min());
        T("max0", ()=>Math.max());
        T("min1", ()=>Math.min(-0));
        T("max1", ()=>Math.max(0));
        T("min2", ()=>Math.min(3,1,2));
        T("max2", ()=>Math.max(3,1,2));
        T("minNaN", ()=>Math.min(1,NaN,3));
        T("maxNaN", ()=>Math.max(1,NaN,3));
        T("minNaNfirst", ()=>Math.min(NaN,1));
        T("minnegzero", ()=>Math.min(-0,0));
        T("maxnegzero", ()=>Math.max(-0,0));
        T("minnegzero2", ()=>Math.min(0,-0));
        T("maxnegzero2", ()=>Math.max(0,-0));
        T("minstr", ()=>Math.min("5","2"));
        T("maxstr", ()=>Math.max("5","2"));
        T("minbool", ()=>Math.min(true,false));
        T("minbigint", ()=>Math.min(1n,2));
        T("maxsym", ()=>Math.max(Symbol(),1));
        T("minnull", ()=>Math.min(null,1));
        T("maxundef", ()=>Math.max(undefined,1));
        let order="";
        function obj(v){ return { valueOf(){ order+="v"+v; return v; } }; }
        T("order-min", ()=>Math.min(obj(5),obj(2),obj(9)));
        print("order="+order);
        let thrown="";
        function bad(){ return { valueOf(){ thrown="threw"; throw new RangeError("boom"); } }; }
        T("throwing", ()=>Math.min(1,bad(),3));
        print("thrown="+thrown);
        let seen="";
        function track(v){ return { valueOf(){ seen+=v+","; return v; } }; }
        T("afterNaN", ()=>Math.max(NaN,track(7),track(3)));
        print("seen="+seen);
        T("minDate", ()=>Math.min(new Date(5), 10));
        T("maxArr", ()=>Math.max([3],[1]));
        let seed=24680;
        function next(){seed=(Math.imul(1664525,seed)+1013904223)>>>0;return seed;}
        function r(){return next()/4294967296;}
        const specials=[0,-0,NaN,Infinity,-Infinity,"5","abc","",null,undefined,true,false];
        for(let i=0;i<4096;i++){
            const which=next()%2;
            const n=next()%6;
            const args=[];
            for(let j=0;j<n;j++){
                const pick=next()%10;
                let v;
                if(pick<4) v=(r()*2-1)*Math.pow(2,(next()%120)-60);
                else if(pick===4) v=specials[next()%specials.length];
                else if(pick===5){const g=new Float64Array(1),h=new BigUint64Array(g.buffer);h[0]=BigInt(next())<<32n|BigInt(next());v=g[0];}
                else if(pick===6) v=Math.floor(r()*2000)-1000;
                else if(pick===7) v=(next()%3===0?"1":"2.5");
                else if(pick===8) v=new Date(next()%1000);
                else v=[next()%100];
                args.push(v);
            }
            let line;
            try{
                if(which===0){
                    if(n===0) line=bits(Math.min());
                    else if(n===1) line=bits(Math.min(args[0]));
                    else if(n===2) line=bits(Math.min(args[0],args[1]));
                    else if(n===3) line=bits(Math.min(args[0],args[1],args[2]));
                    else if(n===4) line=bits(Math.min(args[0],args[1],args[2],args[3]));
                    else line=bits(Math.min(args[0],args[1],args[2],args[3],args[4]));
                } else {
                    if(n===0) line=bits(Math.max());
                    else if(n===1) line=bits(Math.max(args[0]));
                    else if(n===2) line=bits(Math.max(args[0],args[1]));
                    else if(n===3) line=bits(Math.max(args[0],args[1],args[2]));
                    else if(n===4) line=bits(Math.max(args[0],args[1],args[2],args[3]));
                    else line=bits(Math.max(args[0],args[1],args[2],args[3],args[4]));
                }
            }catch(e){ line=e.name; }
            print(line);
        }
    "#;
    let jsc = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let path = std::env::temp_dir().join(format!(
        "jsc-rs-minmax-{}-{}.js",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&path, script).unwrap();
    let output = Command::new(&jsc)
        .arg(&path)
        .output()
        .expect("run native jsc");
    let _ = std::fs::remove_file(&path);
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native jsc failed: {} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let native = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = native.lines().collect();
    // 28 fixed lines (25 cases + order/thrown/seen) + 4096 bounded random ones.
    assert_eq!(lines.len(), 28 + 4096, "bounded line count");

    // Run the identical script through the Rust shell.
    let code = compile(&script.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut rust_lines = Vec::new();
    code.execute_value_with_output(50_000_000, |args| {
        let line = args
            .iter()
            .map(|arg| match arg {
                RuntimeValue::String(units) => String::from_utf16_lossy(units),
                other => other
                    .try_display(jsc_rs::interpreter::HOST_STRING_LIMIT)
                    .unwrap(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        rust_lines.push(line);
    })
    .unwrap();
    assert_eq!(rust_lines.len(), lines.len());
    for (index, (got, want)) in rust_lines.iter().zip(lines.iter()).enumerate() {
        assert_eq!(got, want, "line {index} differs");
    }
}

#[test]
fn random_evaluates_arguments_without_coercing_them() {
    assert_eq!(
        script(
            "let n=0, ok=true;
            for(let i=0;i<256;i++){
                let x=Math.random(++n,Symbol(),1n);
                if(!(x>=0 && x<1 && Number.isInteger(x*9007199254740992))) ok=false;
            }
            ok && n===256"
        )
        .execute(100_000),
        Ok(Word::TRUE)
    );
    assert_eq!(
        value("function draw(Math){return Math.random()} draw({random(){return 42}})").to_number(),
        42.0
    );
}

#[test]
fn math_first_class_hooks_realms_and_proxies() {
    // Math methods work as property getters, setters, and Proxy traps.
    assert_eq!(
        value(
            r#"
            let o1 = {}, o2 = {}, o3 = {}, o4 = {}, o5 = {}, o6 = {};
            Object.defineProperty(o1, "x", { get: Math.min });
            Object.defineProperty(o2, "x", { get: Math.hypot });
            Object.defineProperty(o3, "x", { get: Math.clz32 });
            Object.defineProperty(o4, "x", { get: Math.f16round });
            Object.defineProperty(o5, "x", { get: Math.fround });
            Object.defineProperty(o6, "x", { get: Math.imul });
            let pGet = new Proxy({}, { get: Math.clz32 });
            let pImul = new Proxy({}, { get: Math.imul });
            let oSet = {};
            Object.defineProperty(oSet, "y", { set: Math.clz32 });
            let setErr = "";
            try { oSet.y = 1n; } catch (e) { setErr = e.name; }
            [o1.x, o2.x, o3.x, Number.isNaN(o4.x), Number.isNaN(o5.x), o6.x, pGet.x, pImul.x, setErr].join(",")
            "#
        )
        .as_utf16()
        .unwrap(),
        "Infinity,0,32,true,true,0,32,0,TypeError"
            .encode_utf16()
            .collect::<Vec<_>>()
    );

    // Extracted, call/apply, bind, Reflect.apply, Proxy-wrapped targets and
    // arguments, revoked proxies, and non-constructibility.
    assert_eq!(
        script(
            r#"
            let h = Math.hypot, f16 = Math.f16round, f32 = Math.fround, im = Math.imul, clz = Math.clz32;
            let pHypot = new Proxy(h, {});
            let pImul = new Proxy(im, {
                apply(t, th, a) { return Reflect.apply(t, th, a) + 1; }
            });
            let pMath = new Proxy(Math, {
                get(t, k, r) { return Reflect.get(t, k, r); }
            });
            let revFn = Proxy.revocable(h, {});
            revFn.revoke();
            let revFnErr = false;
            try { revFn.proxy(3, 4); } catch (e) { revFnErr = e instanceof TypeError; }
            let newErrs = true;
            for (let fn of [h, f16, f32, im, clz, pHypot]) {
                let ok = false;
                try { new fn(); } catch (e) { ok = e instanceof TypeError; }
                if (!ok) newErrs = false;
            }
            h(3, 4) === 5 &&
                h.call(null, 1, 2, 2) === 3 &&
                h.apply(null, [3, 4, 12]) === 13 &&
                h.apply(null, { length: 2, 0: 3, 1: 4 }) === 5 &&
                Number.isNaN(h.apply(null, [3, , 4])) &&
                h.bind(null, 3)(4) === 5 &&
                Reflect.apply(h, null, [5, 12]) === 13 &&
                f16.call(null, 1.1) === 1.099609375 &&
                f32.apply(null, [1.1]) === 1.100000023841858 &&
                im.bind(null, 6)(7) === 42 &&
                clz.call(null, 1) === 31 &&
                pHypot(3, 4) === 5 &&
                pImul(6, 7) === 43 &&
                pMath.f16round(1.1) === 1.099609375 &&
                revFnErr &&
                newErrs
            "#
        )
        .execute(200_000),
        Ok(Word::TRUE)
    );

    // Foreign-realm Math methods throw callee-realm TypeErrors for BigInt,
    // Symbol, boxed BigInt/Symbol, and bad Symbol.toPrimitive conversions.
    assert_eq!(
        script(
            r#"
            let g = createGlobalObject();
            let ok = true;
            for (let m of ["hypot", "f16round", "fround", "imul", "clz32"]) {
                for (let bad of [
                    1n,
                    Symbol(),
                    Object(1n),
                    Object(Symbol()),
                    { valueOf() { return 1n; } },
                    { valueOf() { return Symbol(); } },
                    { [Symbol.toPrimitive]() { return {}; } },
                ]) {
                    let caught = null;
                    try { g.Math[m](bad); } catch (e) { caught = e; }
                    if (!(caught instanceof g.TypeError) || (caught instanceof TypeError)) ok = false;
                }
            }
            ok
            "#
        )
        .execute(300_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn math_hypot_f16round_fround_imul_clz32_edges_coercion_gc_budget() {
    // Numerical edges: signed zero, ties-to-even, overflow/underflow, subnormals,
    // high-exponent ToInt32/ToUint32 wrapping (2^63..2^84), and missing args.
    assert_eq!(
        script(
            r#"
            const P = Math.pow;
            const FLT_MAX = (2 - P(2, -23)) * P(2, 127);
            let bitsOk = true;
            for (let k = 0; k < 32; k++) {
                if (Math.clz32(P(2, k)) !== 31 - k) bitsOk = false;
            }
            bitsOk &&
                Object.is(Math.hypot(), 0) &&
                Object.is(Math.hypot(-0), 0) &&
                Object.is(Math.hypot(-0, -0), 0) &&
                Object.is(Math.hypot(-0, -0, -0), 0) &&
                Object.is(Math.hypot(-0, -0, -0, -0), 0) &&
                Math.hypot(1e308, 1e308, 1e308) === 1.7320508075688772e308 &&
                Math.hypot(1e308, 1e308, 1e308, 1e308) === Infinity &&
                Math.hypot(5e-324, 5e-324, 5e-324) === 1e-323 &&
                Math.hypot(Infinity, NaN, 1) === Infinity &&
                Number.isNaN(Math.hypot(NaN, 1, 2, 3)) &&
                Number.isNaN(Math.f16round()) &&
                Object.is(Math.f16round(-0), -0) &&
                Object.is(Math.f16round(-P(2, -25)), -0) &&
                Math.f16round(1023 * P(2, -24) + P(2, -25)) === P(2, -14) &&
                Number.isNaN(Math.fround()) &&
                Object.is(Math.fround(-0), -0) &&
                Object.is(Math.fround(-P(2, -150)), -0) &&
                Math.fround(FLT_MAX) === FLT_MAX &&
                Math.fround(FLT_MAX + P(2, 103)) === Infinity &&
                Math.fround(1 + P(2, -24)) === 1 &&
                Math.fround(1 + 3 * P(2, -24)) === 1 + P(2, -22) &&
                Object.is(Math.imul(), 0) &&
                Object.is(Math.imul(5), 0) &&
                Object.is(Math.imul(-0, 5), 0) &&
                Object.is(Math.imul(-1, 0), 0) &&
                Math.imul(0xffffffff, 0xffffffff) === 1 &&
                Math.imul(-0x80000000, -1) === -0x80000000 &&
                Math.imul(P(2, 63) + P(2, 11), 1) === 2048 &&
                Math.imul(P(2, 83) + P(2, 31), 1) === -2147483648 &&
                Math.imul(P(2, 84), 1) === 0 &&
                Math.clz32() === 32 &&
                Math.clz32(-0) === 32 &&
                Math.clz32(-0.999999) === 32 &&
                Math.clz32(-1.000001) === 0 &&
                Math.clz32(P(2, 32)) === 32 &&
                Math.clz32(P(2, 83) + P(2, 31)) === 0 &&
                Math.clz32(P(2, 84)) === 32
            "#
        )
        .execute(200_000),
        Ok(Word::TRUE)
    );

    // Conversion ordering and non-coercion of unused trailing arguments.
    assert_eq!(
        value(
            r#"
            let log = [];
            let track = (label, v) => ({ [Symbol.toPrimitive](h) { log.push(label + ":" + h); return v; } });
            let bomb = label => ({ valueOf() { log.push("bomb:" + label); throw new RangeError(label); } });
            let e1 = "", e2 = "", e3 = "", e4 = "";
            try { Math.hypot(Infinity, track("h1", 3), bomb("h2"), track("h3", 4)); } catch (e) { e1 = e.name + ":" + e.message; }
            try { Math.hypot(1n, bomb("h4")); } catch (e) { e2 = e.name; }
            try { Math.imul(bomb("i1"), bomb("i2")); } catch (e) { e3 = e.name + ":" + e.message; }
            try { Math.imul(1n, bomb("i3")); } catch (e) { e4 = e.name; }
            let extra = [
                Math.f16round(track("f16", 1.5), bomb("x1"), 1n, Symbol()),
                Math.fround(track("f32", 1.5), bomb("x2"), 1n, Symbol()),
                Math.clz32(track("clz", 1), bomb("x3"), 1n, Symbol()),
                Math.imul(track("im1", 6), track("im2", 7), bomb("x4"), 1n, Symbol()),
            ];
            [e1, e2, e3, e4, extra.join("/"), log.join(",")].join("|")
            "#
        )
        .as_utf16()
        .unwrap(),
        "RangeError:h2|TypeError|RangeError:i1|TypeError|1.5/1.5/31/42|h1:number,bomb:h2,bomb:i1,f16:number,f32:number,clz:number,im1:number,im2:number"
            .encode_utf16()
            .collect::<Vec<_>>()
    );

    // GC inside conversion hooks and VM budget exhaustion.
    assert_eq!(
        script(
            r#"
            let g = createGlobalObject();
            let count = 0;
            function mk(v) {
                return { valueOf() { gc(); edenGC(); fullGC(); count++; return v; } };
            }
            let ok = Math.hypot(mk(3), mk(4), mk(12)) === 13 &&
                g.Math.hypot(mk(5), mk(12)) === 13 &&
                Math.f16round(mk(1.5)) === 1.5 &&
                Math.fround(mk(1.5)) === 1.5 &&
                Math.imul(mk(6), mk(7)) === 42 &&
                Math.clz32(mk(1)) === 31;
            ok && count === 10
            "#
        )
        .execute(200_000),
        Ok(Word::TRUE)
    );

    let hypot_list = script("let a = Array(200).fill(1); Math.hypot(...a)");
    assert!(matches!(
        hypot_list.execute(300),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    let imul_hook = script("Math.imul(1, { valueOf() { while (true) {} } })");
    assert!(matches!(
        imul_hook.execute(300),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
}

/// Bounded differential test of `Math.hypot`, `Math.f16round`, `Math.fround`,
/// `Math.imul`, and `Math.clz32` against pinned native jsc across numerical
/// boundaries, observable conversions, getters/Proxy traps, and foreign realms.
#[test]
#[ignore = "requires the NATIVE_JSC shell"]
fn math_precision_and_coercion_match_native() {
    use std::process::Command;
    let script = r#"
        const f = new Float64Array(1), b = new BigUint64Array(f.buffer);
        function hex(x) {
            if (Number.isNaN(x)) return "nan";
            f[0] = x;
            return b[0].toString(16).padStart(16, "0");
        }
        function check(label, fn) {
            try {
                const v = fn();
                if (typeof v === "number") print(label + "=num:" + hex(v));
                else print(label + "=" + typeof v + ":" + String(v));
            } catch (e) {
                print(label + "!err:" + (e && e.name) + ":" + (e && e.message));
            }
        }
        const P = Math.pow;
        const FLT_MAX = (2 - P(2, -23)) * P(2, 127);
        for (const t of [
            [1.1, 1.3, 1.7], [1.7, 1.3, 1.1], [1.1, 1.3, 1.7, 1.9], [1.9, 1.7, 1.3, 1.1],
            [1e308, 1e308, 1e308], [1e308, 1e308, 1e308, 1e308],
            [1.0378986153331002e308, 1.0378986153331002e308, 1.0378986153331002e308],
            [1.0378986153331004e308, 1.0378986153331004e308, 1.0378986153331004e308],
            [5e-324, 5e-324, 5e-324], [5e-324, 1e-323, 1.5e-323], [1e-320, 2e-320, 3e-320],
            [-0, -0], [-0, -0, -0], [-0, -0, -0, -0], [Infinity, NaN], [NaN, 1, Infinity],
        ]) check("hypot", () => Math.hypot(...t));
        for (const x of [0, -0, NaN, Infinity, -Infinity, P(2, -25), -P(2, -25), 3 * P(2, -25), 1023 * P(2, -24) + P(2, -25), 65504, 65520, -65520]) {
            check("f16", () => Math.f16round(x));
        }
        for (const x of [0, -0, NaN, Infinity, -Infinity, P(2, -150), -P(2, -150), P(2, -126) - P(2, -150), FLT_MAX, FLT_MAX + P(2, 103), 1 + P(2, -24), 1 + 3 * P(2, -24)]) {
            check("f32", () => Math.fround(x));
        }
        for (const [x, y] of [[-0, 5], [-1, 0], [0xffffffff, 0xffffffff], [-0x80000000, -1], [P(2, 63) + P(2, 11), 1], [P(2, 83) + P(2, 31), 1], [P(2, 84), 1]]) {
            check("imul", () => Math.imul(x, y));
        }
        for (const x of [0, -0, 1, -1, -0.999999, -1.000001, P(2, 31), P(2, 32), P(2, 83) + P(2, 31), P(2, 84), NaN, Infinity, -Infinity]) {
            check("clz", () => Math.clz32(x));
        }
        const bomb = { valueOf() { throw new RangeError("boom"); } };
        check("ord_hypot_inf", () => Math.hypot(Infinity, bomb));
        check("ord_hypot_1n", () => Math.hypot(1n, bomb));
        check("ord_imul_1n", () => Math.imul(1n, bomb));
        check("extra_f16", () => Math.f16round(1.1, bomb, 1n, Symbol()));
        check("extra_imul", () => Math.imul(6, 7, bomb, 1n, Symbol()));
        const oGet = {}; Object.defineProperty(oGet, "x", { get: Math.hypot });
        check("getter_hypot", () => oGet.x);
        const pTrap = new Proxy({}, { get: Math.clz32 });
        check("trap_clz32", () => pTrap.x);
        const g = createGlobalObject();
        for (const m of ["hypot", "f16round", "fround", "imul", "clz32"]) {
            let e1 = null;
            try { g.Math[m](1n); } catch (e) { e1 = e; }
            print("realm_" + m + "=" + (e1 instanceof g.TypeError) + "," + (e1 instanceof TypeError));
        }
    "#;
    let jsc = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let path = std::env::temp_dir().join(format!(
        "jsc-rs-math-coercion-{}-{}.js",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&path, script).unwrap();
    let output = Command::new(&jsc)
        .arg(&path)
        .output()
        .expect("run native jsc");
    let _ = std::fs::remove_file(&path);
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native jsc failed: {} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let native: Vec<&str> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(native.len(), 72, "bounded line count");

    let code = compile(&script.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut rust_lines = Vec::new();
    code.execute_value_with_output(50_000_000, |args| {
        let line = args
            .iter()
            .map(|arg| match arg {
                RuntimeValue::String(units) => String::from_utf16_lossy(units),
                other => other
                    .try_display(jsc_rs::interpreter::HOST_STRING_LIMIT)
                    .unwrap(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        rust_lines.push(line);
    })
    .unwrap();
    assert_eq!(rust_lines.len(), native.len());
    for (index, (got, want)) in rust_lines.iter().zip(native.iter()).enumerate() {
        assert_eq!(got, want, "line {index} differs");
    }
}
