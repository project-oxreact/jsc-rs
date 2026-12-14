// SPDX-License-Identifier: BSD-3-Clause
//! Regression and native-comparison coverage for Promise.prototype.finally and
//! Promise microtask property lookups on Proxies (Agent 08, backlog
//! test/built-ins/Promise/prototype/finally/this-value-proxy.js).

use jsc_rs::{compiler, interpreter::RuntimeValue};
use std::process::Command;

fn units(source: &str) -> Vec<u16> {
    source.encode_utf16().collect()
}

fn format_line(output: &mut String, args: &[RuntimeValue]) {
    let values: Vec<_> = args.iter().map(|v| v.try_display(128).unwrap()).collect();
    output.push_str(&values.join(" "));
    output.push('\n');
}

fn run_script(source: &str) -> String {
    let script = compiler::compile(&units(source)).unwrap();
    let mut output = String::new();
    script
        .execute_value_with_output(400_000, |args| format_line(&mut output, args))
        .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    output
}

const PROMISE_PROXY_CASES: &[(&str, &str)] = &[
    (
        // Matches Test262 test/built-ins/Promise/prototype/finally/this-value-proxy.js
        r#"
        var called = false;
        var p = new Proxy(Promise.resolve(), {});
        var oldThen = Promise.prototype.then;
        Promise.prototype.then = () => { called = true; };
        Promise.prototype.finally.call(p);
        Promise.prototype.then = oldThen;
        print("called", called);
        "#,
        "called true\n",
    ),
    (
        // Unmodified Promise.prototype.then still enforces brand check on proxy receiver
        r#"
        let p = new Proxy(Promise.resolve(), {});
        try {
            Promise.prototype.finally.call(p, () => {});
            print("unexpected");
        } catch (e) {
            print(e.name, e.message);
        }
        "#,
        "TypeError |this| is not a Promise\n",
    ),
    (
        // Observable get trap ordering, receiver identity, and custom then dispatch
        r#"
        let log = [];
        let p = new Proxy({}, {
            get(target, prop, receiver) {
                log.push(String(prop) + ":" + (receiver === p));
                if (prop === "constructor") return Promise;
                if (prop === "then") return function(onF, onR) {
                    log.push("then:" + (this === p) + ":" + typeof onF + ":" + typeof onR);
                    return "custom-result";
                };
            }
        });
        let r = Promise.prototype.finally.call(p, () => {});
        print(r, log.join(","));
        "#,
        "custom-result constructor:true,then:true,then:true:function:function\n",
    ),
    (
        // Handler getter for `get` trap (two-stage lookup + trap invocation)
        r#"
        let log = [];
        let handler = {
            get get() {
                log.push("handler-get");
                return function(t, k, r) {
                    log.push("trap:" + String(k));
                    if (k === "constructor") return undefined;
                    if (k === "then") return () => "ok4";
                };
            }
        };
        let p = new Proxy({}, handler);
        print(Promise.prototype.finally.call(p, 123), log.join(","));
        "#,
        "ok4 handler-get,trap:constructor,handler-get,trap:then\n",
    ),
    (
        // Negative controls: revoked proxy, throwing get trap, non-callable then, primitive receiver
        r#"
        let { proxy, revoke } = Proxy.revocable(Promise.resolve(), {});
        revoke();
        try { Promise.prototype.finally.call(proxy, () => {}); } catch (e) { print("revoked", e.name); }

        let throwing = new Proxy({}, { get() { throw new RangeError("trap-boom"); } });
        try { Promise.prototype.finally.call(throwing, () => {}); } catch (e) { print("throw", e.name, e.message); }

        let badThen = new Proxy({}, {
            get(t, k) {
                if (k === "constructor") return Promise;
                if (k === "then") return 42;
            }
        });
        try { Promise.prototype.finally.call(badThen, () => {}); } catch (e) { print("badThen", e.name); }

        for (let v of [null, undefined, 1, "x", true]) {
            try { Promise.prototype.finally.call(v, () => {}); } catch (e) { print("prim", String(v), e.name); }
        }
        "#,
        "revoked TypeError\nthrow RangeError trap-boom\nbadThen TypeError\nprim null TypeError\nprim undefined TypeError\nprim 1 TypeError\nprim x TypeError\nprim true TypeError\n",
    ),
    (
        // Proxy invariant check failure during Promise.prototype.finally
        r#"
        let target = {};
        Object.defineProperty(target, "constructor", { value: Promise, writable: false, configurable: false });
        let p = new Proxy(target, { get() { return 123; } });
        try {
            Promise.prototype.finally.call(p, () => {});
            print("unexpected");
        } catch (e) {
            print("invariant", e.name);
        }
        "#,
        "invariant TypeError\n",
    ),
    (
        // Proxy constructor with Symbol.species trap, constructible proxy capability, revoked constructible proxy
        r#"
        let log = [];
        let C = new Proxy(function(exec) { exec(() => {}, () => {}); }, {
            get(t, k) {
                log.push("C." + String(k));
                if (k === Symbol.species) return Promise;
                return t[k];
            }
        });
        let p = { constructor: C, then(a, b) { log.push("then:" + typeof a); return "ok6"; } };
        print(Promise.prototype.finally.call(p, () => {}), log.join(","));

        let clog = [];
        function Base(exec) {
            clog.push("Base");
            exec(v => clog.push("res:" + v), e => clog.push("rej:" + e));
        }
        let ConstructProxy = new Proxy(Base, {
            construct(target, args, newTarget) {
                clog.push("construct:" + (newTarget === ConstructProxy));
                return new target(...args);
            }
        });
        Promise.resolve.call(ConstructProxy, 99);
        print("cap", clog.join(","));

        let { proxy: RevokedC, revoke } = Proxy.revocable(Base, {});
        revoke();
        try { Promise.resolve.call(RevokedC, 1); } catch (e) { print("revoked-cap", e.name); }
        "#,
        "ok6 C.Symbol(Symbol.species),then:function\ncap construct:true,Base,res:99\nrevoked-cap TypeError\n",
    ),
    (
        // Proxy callback and proxy thenable returned from onFinally, plus Promise.prototype.catch and Promise.all
        r#"
        let log = [];
        let onFinally = new Proxy(() => {
            log.push("onFinally");
            return new Proxy({}, {
                get(t, k) {
                    log.push("get:" + String(k));
                    if (k === "then") return (res) => { log.push("call:then"); res("ignored"); };
                }
            });
        }, {
            apply(t, thisArg, args) {
                log.push("apply:" + args.length);
                return t.apply(thisArg, args);
            }
        });
        Promise.resolve(42).finally(onFinally).then(v => {
            log.push("final:" + v);
            print("thenable", log.join(","));
        });

        let catchProxy = new Proxy({}, {
            get(t, k, r) {
                if (k === "then") return function(onF, onR) {
                    return (this === catchProxy) + ":" + (onF === undefined) + ":" + typeof onR;
                };
            }
        });
        print("catch", Promise.prototype.catch.call(catchProxy, () => {}));

        let iter = new Proxy({}, {
            get(t, k) {
                if (k === Symbol.iterator) return () => new Proxy({ i: 0 }, {
                    get(it, ik) {
                        if (ik === "next") return () => {
                            if (it.i < 2) {
                                let v = ++it.i;
                                return new Proxy({ value: v * 10, done: false }, {});
                            }
                            return new Proxy({ done: true }, {});
                        };
                    }
                });
            }
        });
        Promise.all(iter).then(arr => print("all", arr.join(",")));
        "#,
        "catch true:true:function\nall 10,20\nthenable apply:0,onFinally,get:then,call:then,final:42\n",
    ),
    (
        // Nested proxy + forced edenGC/fullGC inside get trap during Promise.prototype.finally
        r#"
        let log = [];
        let inner = new Proxy(Promise.resolve(5), {});
        let outer = new Proxy(inner, {
            get(t, k, r) {
                edenGC();
                fullGC();
                log.push(String(k));
                if (k === "then") return (onF, onR) => {
                    fullGC();
                    return typeof onF + ":" + typeof onR;
                };
                return Reflect.get(t, k, r);
            }
        });
        print("gc", Promise.prototype.finally.call(outer, () => {}), log.join(","));
        "#,
        "gc function:function constructor,then\n",
    ),
    (
        // Promise.resolve / Promise.reject fast path identity and negative controls
        r#"
        let p = Promise.resolve(42);
        print("same", Promise.resolve(p) === p);

        // Overridden own constructor must bypass fast path and invoke getter
        let getterRan = false;
        let q = Promise.resolve(1);
        Object.defineProperty(q, "constructor", {
            get() { getterRan = true; return Promise; }
        });
        print("override", Promise.resolve(q) === q, getterRan);

        // RegExp is an object and must check RegExp.prototype.then (not treated as primitive)
        let reThenRan = false;
        RegExp.prototype.then = function(res) { reThenRan = true; res("from-re"); };
        Promise.resolve(/abc/).then(v => {
            delete RegExp.prototype.then;
            print("re", reThenRan, v);
        });

        // Promise.reject fast path preserves reason and rejection chain
        Promise.reject("boom-fast").catch(e => print("rej", e));

        // Documented load of repeated Promise.resolve(42) calls
        let last;
        for (let i = 0; i < 2000; ++i) {
            last = Promise.resolve(i);
        }
        last.then(v => print("load", v));
        "#,
        "same true\noverride true true\nrej boom-fast\nload 1999\nre true from-re\n",
    ),
];

#[test]
fn promise_finally_and_microtask_proxy_cases_pass() {
    for &(source, expected) in PROMISE_PROXY_CASES {
        assert_eq!(run_script(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_promise_finally_and_microtask_proxy_parity() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for &(source, expected) in PROMISE_PROXY_CASES {
        let out = Command::new(&native).args(["-e", source]).output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, expected.as_bytes(), "{source}");
        assert_eq!(out.stdout, run_script(source).as_bytes(), "{source}");
    }
}
