// SPDX-License-Identifier: BSD-3-Clause
//! Interpreter per-site property caches. Cached and uncached runs must agree
//! on values, property order, receivers, errors and budgets. The counters and
//! events prove that `get_by_id`/`put_by_id` used a guarded slot or fell back
//! before running a hook.

use jsc_rs::compiler::{PropertyCacheRun, Script, compile};
use jsc_rs::inline_cache::SlowReason;
use jsc_rs::interpreter::{PropertyCacheOutcome, RuntimeValue};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::ffi::OsStr;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::path::{Path, PathBuf};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::process::{Command, Output};

fn compile_js(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile js")
}

fn run(source: &str, enabled: bool) -> PropertyCacheRun {
    compile_js(source).execute_value_with_property_cache(500_000, enabled, true)
}

fn run_output(source: &str, enabled: bool) -> (PropertyCacheRun, Vec<Vec<RuntimeValue>>) {
    let script = compile_js(source);
    let mut output = Vec::new();
    let run = script.execute_value_with_property_cache_output(500_000, enabled, true, |args| {
        output.push(args.to_vec());
        Ok(())
    });
    (run, output)
}

fn assert_same_as_uncached(source: &str) -> PropertyCacheRun {
    let (cached, cached_out) = run_output(source, true);
    let (plain, plain_out) = run_output(source, false);
    assert_eq!(cached_out, plain_out, "printed output differs\n{source}");
    assert_eq!(
        format!("{:?}", cached.result),
        format!("{:?}", plain.result),
        "completion differs\n{source}"
    );
    cached
}

#[test]
fn own_inherited_and_absent_reads_and_updates_hit_guarded_slots() {
    let source = "
        function readX(o) { return o.x; }
        function writeX(o, v) { o.x = v; return o.x; }
        let own = { x: 1 };
        let proto = { x: 5 };
        let child = Object.create(proto);
        let missing = {};
        let sum = 0;
        for (let i = 0; i < 20; i++) {
            sum += readX(own) + writeX(own, i);
            sum += readX(child);
            if (readX(missing) !== undefined) throw 1;
        }
        print('own', own.x, 'child', readX(child), 'sum', sum);
        print('keys', Reflect.ownKeys(own).join(','), Reflect.ownKeys(child).join(','));
        sum + own.x;
    ";
    let run = assert_same_as_uncached(source);
    let stats = &run.stats;
    assert!(stats.hits >= 40, "{stats:?}");
    assert_eq!(stats.lookups, stats.hits + stats.absences + stats.misses);
    assert!(stats.absences >= 1, "{stats:?}");
    assert!(stats.slow(SlowReason::Accessor) == 0, "{stats:?}");
    assert!(
        run.events
            .iter()
            .any(|event| event.outcome == PropertyCacheOutcome::Absent),
        "a guarded absence must be observable: {:?}",
        run.events
    );
}

#[test]
fn own_writes_use_guarded_slots_and_report_put_events() {
    let source = "
        function setX(o, v) { o.x = v; }
        let o = { x: 0 };
        for (let i = 0; i < 20; i++) setX(o, i);
        print(o.x);
        o.x;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.stats.hits >= 20, "{:?}", run.stats);
    assert!(
        run.events.iter().any(|event| {
            event.kind == jsc_rs::inline_cache::AccessKind::Put
                && matches!(event.outcome, PropertyCacheOutcome::Hit(_))
        }),
        "the put site must show a guarded hit: {:?}",
        run.events
    );
}

#[test]
fn put_plans_refuse_prototype_accessors_and_new_properties_before_effects() {
    let source = "
        function putX(o, v) { o.x = v; }
        function putStrict(o, v) { 'use strict'; o.x = v; }
        function readX(o) { return o.x; }
        let protoData = { x: 1 };
        let child = Object.create(protoData);
        let setterCalls = 0;
        let protoSetter = { set x(v) { setterCalls++; } };
        let setterChild = Object.create(protoSetter);
        let fresh = {};
        let ro = {};
        Object.defineProperty(ro, 'x', { value: 1, writable: false, configurable: true });
        let sum = 0;
        for (let i = 0; i < 8; i++) {
            putX(child, i);
            sum += readX(child);
            putX(setterChild, i);
            putX(fresh, i);
            sum += readX(fresh);
            try { putStrict(ro, i); } catch (e) { if (e.name !== 'TypeError') throw e; }
        }
        print(sum, setterCalls, child.x, fresh.x);
        sum + setterCalls;
    ";
    let run = assert_same_as_uncached(source);
    let stats = &run.stats;
    assert!(stats.slow(SlowReason::StoreOnPrototype) >= 1, "{stats:?}");
    assert!(stats.slow(SlowReason::StoreNewProperty) >= 1, "{stats:?}");
    assert!(stats.slow(SlowReason::Accessor) >= 1, "{stats:?}");
    assert!(stats.slow(SlowReason::ReadOnly) >= 1, "{stats:?}");
    assert!(stats.hits >= 8, "{stats:?}");
}

#[test]
fn inherited_data_reads_drop_when_the_prototype_becomes_an_accessor() {
    let source = "
        function readX(o) { return o.x; }
        let proto = { x: 1 };
        let child = Object.create(proto);
        let seen = [];
        for (let i = 0; i < 8; i++) seen.push(readX(child));
        let calls = 0;
        Object.defineProperty(proto, 'x', {
            get() { calls++; return 2; }, configurable: true
        });
        seen.push(readX(child));
        delete proto.x;
        seen.push(String(readX(child)));
        proto.x = 3;
        seen.push(readX(child));
        gc();
        fullGC();
        seen.push(readX(child));
        print(seen.join(','), calls);
        seen.length + calls;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.stats.hits >= 8, "{:?}", run.stats);
    assert!(run.stats.invalidations >= 1, "{:?}", run.stats);
    assert!(run.stats.slow(SlowReason::Accessor) >= 1, "{:?}", run.stats);
}

#[test]
fn in_negative_and_inherited_presence_plans_refuse_hooks_and_exotics() {
    let source = "
        function hasX(o) { return 'x' in o; }
        function hasM(o) { return 'm' in o; }
        let proto = { x: 1 };
        let child = Object.create(proto);
        let sum = 0;
        for (let i = 0; i < 8; i++) {
            sum += hasX(child) ? 1 : 0;
            sum += hasM(child) ? 10 : 0;
        }
        gc();
        proto.m = 2;
        sum += hasM(child) ? 1 : 0;
        delete proto.x;
        sum += hasX(child) ? 1 : 0;
        Object.setPrototypeOf(child, { x: 3 });
        sum += hasX(child) ? 1 : 0;
        sum += hasM(child) ? 1 : 0;
        let getterCalls = 0;
        let acc = { get x() { getterCalls++; return 1; } };
        for (let i = 0; i < 8; i++) sum += hasX(acc) ? 1 : 0;
        let thrower = { get x() { throw new RangeError('must not run'); } };
        let throwerChild = Object.create(thrower);
        for (let i = 0; i < 8; i++) {
            sum += hasX(thrower) ? 1 : 0;
            sum += hasX(throwerChild) ? 1 : 0;
        }
        let proxyHits = 0;
        let proxy = new Proxy({ x: 1 }, { has(t, k) { proxyHits++; return k in t; } });
        for (let i = 0; i < 8; i++) sum += hasX(proxy) ? 1 : 0;
        let arr = [1, 2];
        for (let i = 0; i < 8; i++) {
            sum += (0 in arr ? 1 : 0) + (9 in arr ? 1 : 0);
        }
        let typed = new Uint8Array(2);
        for (let i = 0; i < 8; i++) sum += (0 in typed ? 1 : 0) + (9 in typed ? 1 : 0);
        let buffer = new ArrayBuffer(8);
        let view = new DataView(buffer);
        let iter = [][Symbol.iterator]();
        let mapIter = new Map().entries();
        let map = new Map();
        for (let i = 0; i < 8; i++) {
            sum += (Symbol.iterator in arr) ? 1 : 0;
            sum += (Symbol.iterator in map) ? 1 : 0;
            sum += (Symbol.iterator in proxy) ? 1 : 0;
        }
        for (let i = 0; i < 8; i++) {
            sum += ('resize' in buffer) ? 1 : 0;
            sum += ('transfer' in buffer) ? 1 : 0;
            sum += ('getInt8' in view) ? 1 : 0;
            sum += ('buffer' in view) ? 1 : 0;
            sum += ('byteOffset' in view) ? 1 : 0;
            sum += ('byteLength' in view) ? 1 : 0;
            sum += ('next' in iter) ? 1 : 0;
            sum += ('next' in mapIter) ? 1 : 0;
        }
        print(sum, getterCalls, proxyHits, 0 in arr, 9 in arr);
        sum + getterCalls + proxyHits;
    ";
    let run = assert_same_as_uncached(source);
    let stats = &run.stats;
    assert!(stats.hits >= 8, "{stats:?}");
    assert!(stats.absences >= 1, "{stats:?}");
    assert!(stats.invalidations >= 1, "{stats:?}");
    assert!(
        stats.slow(SlowReason::StaleSnapshot) >= 1,
        "array index presence checks must refuse the shape cache: {stats:?}"
    );
    assert!(
        run.events
            .iter()
            .any(|event| event.kind == jsc_rs::inline_cache::AccessKind::In),
        "{:?}",
        run.events
    );
}

#[test]
fn deep_inherited_and_negative_plans_survive_replacement_getters_and_gc() {
    let source = "
        function rX(o) { return o.x; }
        function rMiss(o) { return o.missing; }
        let root = { x: 1 };
        let p1 = Object.create(root);
        let p2 = Object.create(p1);
        let p3 = Object.create(p2);
        let child = Object.create(p3);
        let log = [];
        for (let i = 0; i < 8; i++) {
            log.push(rX(child));
            if (rMiss(child) !== undefined) throw 1;
        }
        gc();
        fullGC();
        root.missing = 2;
        log.push(rMiss(child));
        Object.setPrototypeOf(p2, null);
        log.push(String(rX(child)));
        Object.setPrototypeOf(p2, p1);
        log.push(rX(child));
        Object.setPrototypeOf(child, { x: 9 });
        log.push(rX(child));
        Object.setPrototypeOf(child, null);
        log.push(String(rX(child)));
        let getterCalls = 0;
        let getterParent = Object.create(root);
        Object.defineProperty(getterParent, 'x', {
            get() { getterCalls++; return 3; }, configurable: true
        });
        let getterChild = Object.create(getterParent);
        for (let i = 0; i < 8; i++) log.push(rX(getterChild));
        let proxyHits = 0;
        let proxyParent = new Proxy({ x: 5 }, {
            get(t, k) { if (k === 'x') proxyHits++; return t[k]; }
        });
        let proxyChild = Object.create(proxyParent);
        for (let i = 0; i < 8; i++) log.push(rX(proxyChild));
        gc();
        log.push(rMiss(proxyChild) === undefined ? 'miss' : 'bad');
        print(log.join(','), getterCalls, proxyHits);
        log.length + getterCalls + proxyHits;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.stats.hits >= 8, "{:?}", run.stats);
    assert!(run.stats.absences >= 1, "{:?}", run.stats);
    assert!(run.stats.invalidations >= 1, "{:?}", run.stats);
    assert!(run.stats.slow(SlowReason::Accessor) >= 1, "{:?}", run.stats);
    assert!(
        run.stats.slow(SlowReason::StaleSnapshot) >= 1,
        "a proxy on the prototype chain must refuse the shape cache: {:?}",
        run.stats
    );
}

#[test]
fn dictionary_growth_deletion_and_gc_invalidate_negative_plans() {
    let source = "
        function readLast(o) { return o.p149; }
        function readQ(o) { return o.q; }
        let o = {};
        let sum = 0;
        for (let i = 0; i < 150; i++) o['p' + i] = i;
        for (let r = 0; r < 8; r++) {
            sum += readLast(o);
            if (readQ(o) !== undefined) sum += 1000;
        }
        for (let i = 0; i < 150; i++) delete o['p' + i];
        sum += readLast(o) === undefined ? 1 : 0;
        sum += readQ(o) === undefined ? 1 : 0;
        o.q = 1;
        sum += readQ(o);
        gc();
        fullGC();
        o.q = 2;
        sum += readQ(o);
        print(sum, Reflect.ownKeys(o).join(','));
        sum;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.stats.hits >= 8, "{:?}", run.stats);
    assert!(run.stats.absences >= 1, "{:?}", run.stats);
    assert!(run.stats.invalidations >= 1, "{:?}", run.stats);
    assert!(run.result.is_ok(), "{:?}", run.result);
}

#[test]
fn primitive_and_indexed_keys_cache_plain_objects_and_refuse_arrays() {
    let source = "
        function r3(o) { return o[3]; }
        function rTrue(o) { return o[true]; }
        function rNull(o) { return o[null]; }
        function rBig(o) { return o[1n]; }
        function rMissing(o) { return o[9]; }
        function w3(o, v) { o[3] = v; return o[3]; }
        function wMissing(o, v) { o[9] = v; return o[9]; }
        function a0(o) { return o[0]; }
        function setA0(o, v) { o[0] = v; return o[0]; }
        let o = {};
        o[3] = 4; o[true] = 5; o[null] = 6; o[1n] = 7;
        let sum = 0;
        for (let i = 0; i < 16; i++) {
            sum += r3(o) + rTrue(o) + rNull(o) + rBig(o) + w3(o, i);
            if (rMissing(o) !== undefined) throw 1;
        }
        let later = rMissing(o);
        sum += wMissing(o, 10);
        let after = rMissing(o);
        let arr = [1, 2];
        let arrSum = 0;
        for (let i = 0; i < 16; i++) arrSum += a0(arr) + setA0(arr, i);
        let hole = arr[9];
        print(sum, later, after, arrSum, arr.length, String(hole));
        sum + arrSum + after;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.stats.hits >= 16, "{:?}", run.stats);
    assert!(run.stats.absences >= 1, "{:?}", run.stats);
    assert!(
        run.stats.slow(SlowReason::StaleSnapshot) >= 1,
        "array index sites must refuse the shape cache: {:?}",
        run.stats
    );
    assert!(run.stats.invalidations >= 1, "{:?}", run.stats);
}

#[test]
fn computed_string_and_symbol_keys_hit_and_key_churn_is_megamorphic() {
    let source = "
        function getKey(o, k) { return o[k]; }
        function putKey(o, k, v) { o[k] = v; return o[k]; }
        function hasKey(o, k) { return k in o; }
        let o = { a: 1, b: 2 };
        let sa = Symbol('a'), sb = Symbol('b');
        let s = {};
        s[sa] = 1; s[sb] = 2;
        let keys = ['a', 'b'];
        let sum = 0;
        for (let i = 0; i < 16; i++) {
            let k = keys[i % 2];
            sum += getKey(o, k) + putKey(o, k, i) + (hasKey(o, k) ? 1 : 0);
            let sym = i % 2 === 0 ? sa : sb;
            sum += getKey(s, sym) + putKey(s, sym, i) + (hasKey(s, sym) ? 1 : 0);
        }
        let churn = ['c', 'd', 'e', 'f', 'g', 'h'];
        for (let i = 0; i < churn.length; i++) o[churn[i]] = i;
        for (let i = 0; i < 24; i++) {
            let k = churn[i % churn.length];
            sum += getKey(o, k) + (hasKey(o, k) ? 1 : 0);
        }
        let hookCalls = 0;
        let objectKey = { toString() { hookCalls++; return 'a'; } };
        for (let i = 0; i < 16; i++) {
            sum += getKey(o, objectKey);
            sum += putKey(o, objectKey, i);
            sum += hasKey(o, objectKey) ? 1 : 0;
        }
        print(sum, o.a, s[sa], hookCalls, o.length);
        sum + hookCalls;
    ";
    let run = assert_same_as_uncached(source);
    let stats = &run.stats;
    assert!(stats.hits >= 32, "{stats:?}");
    assert!(stats.slow(SlowReason::Megamorphic) >= 1, "{stats:?}");
    assert!(stats.invalidations >= 1, "{stats:?}");
    assert!(
        run.events
            .iter()
            .any(|event| { event.outcome == PropertyCacheOutcome::Miss(SlowReason::Megamorphic) }),
        "key churn must fall back as megamorphic: {:?}",
        run.events
    );
}

#[test]
fn bounded_computed_key_loop_hits_without_key_growth() {
    let source = "
        function getKey(o, k) { return o[k]; }
        let o = { x: 1 };
        let k = 'x';
        let sum = 0;
        for (let i = 0; i < 4096; i++) sum += getKey(o, k);
        print(sum);
        sum;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.stats.hits >= 4000, "{:?}", run.stats);
    assert!(run.result.is_ok(), "{:?}", run.result);
}

#[test]
fn dense_and_holey_array_elements_use_validated_indexed_paths() {
    let source = "
        function get0(a) { return a[0]; }
        function set0(a, v) { a[0] = v; return a[0]; }
        function has0(a) { return 0 in a; }
        let a = [1, 2, 3];
        let sum = 0;
        for (let i = 0; i < 16; i++) sum += get0(a) + set0(a, i) + (has0(a) ? 1 : 0);
        let holey = [, 2];
        for (let i = 0; i < 8; i++) {
            sum += get0(holey) === undefined ? 1 : 0;
            sum += has0(holey) ? 1 : 0;
        }
        let negative = [1];
        for (let i = 0; i < 8; i++) {
            sum += get0(negative);
            sum += 9 in negative ? 1 : 0;
        }
        delete a[0];
        sum += get0(a) === undefined ? 1 : 0;
        a[0] = 4;
        a.length = 0;
        sum += get0(a) === undefined ? 1 : 0;
        a[0] = 5;
        a[7] = 6;
        sum += get0(a) + a[7];
        let getterCalls = 0;
        let acc = [1];
        Object.defineProperty(acc, 0, { get() { getterCalls++; return 7; }, configurable: true });
        for (let i = 0; i < 8; i++) sum += get0(acc);
        let ro = [1];
        Object.defineProperty(ro, 0, { writable: false });
        let strictErr = '';
        function strictSet(a, v) { 'use strict'; a[0] = v; }
        try { strictSet(ro, 2); } catch (e) { strictErr = e.name; }
        let typed = new Uint8Array(2);
        let proxyHits = 0;
        let proxy = new Proxy([1], { get(t, k) { proxyHits++; return t[k]; } });
        for (let i = 0; i < 8; i++) sum += typed[0] + proxy[0];
        print(sum, getterCalls, strictErr, proxyHits, a.length);
        sum + getterCalls + proxyHits;
    ";
    let run = assert_same_as_uncached(source);
    let stats = &run.stats;
    assert!(stats.hits >= 48, "{stats:?}");
    assert!(stats.slow(SlowReason::Accessor) >= 1, "{stats:?}");
    assert!(stats.slow(SlowReason::ReadOnly) >= 1, "{stats:?}");
    assert!(stats.slow(SlowReason::StaleSnapshot) >= 1, "{stats:?}");
}

#[test]
fn polymorphic_learning_is_bounded_and_degrades_to_megamorphic() {
    let source = "
        function getK(o) { return o.k; }
        let a = { k: 1 }, b = { a: 0, k: 2 }, c = { b: 0, k: 3 }, d = { c: 0, k: 4 };
        let e = { d: 0, k: 5 }, f = { e: 0, k: 6 };
        let sum = 0;
        for (let r = 0; r < 3; r++) sum += getK(a) + getK(b) + getK(c) + getK(d);
        let poly = sum;
        for (let r = 0; r < 3; r++) sum += getK(e) + getK(f);
        print('poly', poly, 'sum', sum);
        sum;
    ";
    let run = assert_same_as_uncached(source);
    let stats = &run.stats;
    assert!(stats.hits >= 12, "{stats:?}");
    assert!(stats.slow(SlowReason::Megamorphic) >= 1, "{stats:?}");
    assert!(stats.invalidations >= 1, "{stats:?}");
    assert!(
        run.events
            .iter()
            .any(|event| { event.outcome == PropertyCacheOutcome::Miss(SlowReason::Megamorphic) }),
        "megamorphic fallback must be observable: {:?}",
        run.events
    );
}

#[test]
fn hooks_exotics_and_attributes_fall_back_without_repeating_effects() {
    let source = "
        function readX(o) { return o.x; }
        function writeX(o, v) { 'use strict'; o.x = v; return o.x; }
        let log = [];
        let acc = {
            get x() { log.push(this === acc ? 'get' : 'bad'); return 3; },
            set x(v) { log.push('set:' + v); }
        };
        let proxyLog = 0;
        let proxy = new Proxy({ x: 2 }, {
            get(t, k) { proxyLog++; return t[k]; },
            set(t, k, v) { proxyLog++; t[k] = v; return true; }
        });
        let typed = new Uint8Array(2);
        typed.x = 7;
        arr = [1, 2];
        arr.x = 8;
        let ro = {};
        Object.defineProperty(ro, 'x', { value: 1, writable: false, configurable: true });
        let getterThrows = { get x() { throw new RangeError('boom'); } };
        let result = 0;
        for (let i = 0; i < 12; i++) {
            result += readX(acc);
            writeX(acc, i);
            result += readX(proxy);
            writeX(proxy, i);
            result += readX(typed);
            writeX(typed, i);
            result += readX(arr);
            writeX(arr, i);
        }
        let roErr = '';
        try { writeX(ro, 9); } catch (e) { roErr = e.name; }
        let gtErr = '';
        try { readX(getterThrows); } catch (e) { gtErr = e.name + '|' + e.message; }
        let privateValue = 0;
        class C {
            #x = 4;
            read() { return this.#x; }
        }
        privateValue = new C().read();
        print(log.join(','), proxyLog, typed.x, arr.x, ro.x, roErr, gtErr, privateValue);
        result + proxyLog;
    ";
    let run = assert_same_as_uncached(source);
    let stats = &run.stats;
    assert!(stats.slow(SlowReason::Accessor) >= 1, "{stats:?}");
    assert!(stats.slow(SlowReason::ReadOnly) >= 1, "{stats:?}");
    assert!(stats.ineligible >= 1, "{stats:?}");
    assert_eq!(
        stats.slow(SlowReason::Accessor),
        run.events
            .iter()
            .filter(|event| { event.outcome == PropertyCacheOutcome::Miss(SlowReason::Accessor) })
            .count()
    );
}

#[test]
fn prototype_mutation_delete_redefine_and_attributes_refresh_guards() {
    let source = "
        function readX(o) { return o.x; }
        function writeX(o, v) { o.x = v; return o.x; }
        let proto = { x: 1 };
        let child = Object.create(proto);
        let seen = [];
        for (let i = 0; i < 8; i++) seen.push(readX(child));
        proto.x = 2;
        seen.push(readX(child));
        delete proto.x;
        seen.push(String(readX(child)));
        Object.defineProperty(child, 'x', {
            get() { return 3; }, set(v) { seen.push('set'); }, configurable: true
        });
        seen.push(readX(child));
        writeX(child, 4);
        delete child.x;
        seen.push(String(readX(child)));
        child.x = 5;
        seen.push(readX(child), writeX(child, 6));
        Object.defineProperty(child, 'x', { writable: false });
        let err = '';
        try { writeX(child, 7); } catch (e) { err = e.name; }
        print(seen.join(','), err);
        seen.length;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.stats.hits >= 8, "{:?}", run.stats);
    assert!(run.stats.misses >= 2, "{:?}", run.stats);
    assert!(run.stats.invalidations >= 1, "{:?}", run.stats);
}

#[test]
fn cross_realm_and_gc_keep_guards_safe() {
    let source = "
        function readX(o) { return o.x; }
        function writeX(o, v) { o.x = v; return o.x; }
        let g = createGlobalObject();
        let foreign = g.eval('({ x: 11 })');
        let local = { x: 12 };
        let sum = 0;
        for (let i = 0; i < 8; i++) sum += readX(foreign) + readX(local);
        sum += writeX(foreign, 21) + writeX(local, 22);
        gc();
        fullGC();
        sum += readX(foreign) + readX(local);
        let proto = g.eval('({ x: 13 })');
        let child = Object.create(proto);
        for (let i = 0; i < 8; i++) sum += readX(child);
        proto.x = 14;
        sum += readX(child);
        print(sum);
        sum;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.stats.hits >= 16, "{:?}", run.stats);
}

#[test]
fn each_run_starts_with_a_fresh_cache_session() {
    let source = "
        function readX(o) { return o.x; }
        let o = { x: 1 };
        let sum = 0;
        for (let i = 0; i < 8; i++) sum += readX(o);
        sum;
    ";
    let script = compile_js(source);
    let first = script.execute_value_with_property_cache(200_000, true, true);
    let second = script.execute_value_with_property_cache(200_000, true, true);
    assert!(first.result.is_ok(), "{:?}", first.result);
    assert_eq!(
        format!("{:?}", first.result),
        format!("{:?}", second.result)
    );
    assert!(first.stats.hits > 0, "{:?}", first.stats);
    assert_eq!(first.stats, second.stats);
    assert_eq!(first.events, second.events);
}

#[test]
fn eval_function_constructor_and_computed_keys_stay_correct() {
    let source = "
        let o = { a: 1, b: 2, c: 3 };
        let keys = ['a', 'b', 'c'];
        let computed = 0;
        for (let r = 0; r < 8; r++)
            for (let i = 0; i < keys.length; i++) computed += o[keys[i]];
        let evalSum = 0;
        for (let i = 0; i < 8; i++) evalSum += eval('o.a');
        let f = new Function('o', 'return o.b');
        let functionSum = 0;
        for (let i = 0; i < 8; i++) functionSum += f(o);
        let before = eval('o.a');
        o.a = 9;
        let after = eval('o.a');
        print(computed, evalSum, functionSum, before, after);
        computed + evalSum + functionSum + after;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.result.is_ok(), "{:?}", run.result);
}

#[cfg(feature = "baseline-jit")]
#[test]
fn a_reused_baseline_tier_does_not_reuse_guards_across_runs() {
    let source = "
        function readX(o) { return o.x; }
        let o = { x: 1 };
        let sum = 0;
        for (let i = 0; i < 48; i++) sum += readX(o);
        sum;
    ";
    let script = compile_js(source);
    let mut tier = jsc_rs::baseline::BaselineTier::new(&script);
    let first = tier.execute_value(200_000).unwrap();
    let second = tier.execute_value(200_000).unwrap();
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
    let stats = tier.stats();
    assert!(stats.property_cache_hits > 0, "{stats:?}");
    assert!(
        stats.property_cache_invalidations >= 1,
        "the second run has a new shape graph: {stats:?}"
    );
}

#[test]
fn budget_consumption_is_identical_with_cached_and_uncached_sites() {
    let source = "
        function step(o, delta) {
            o.n = o.n + delta;
            return o.n;
        }
        let plain = { n: 0 };
        let backing = 10;
        let acc = { get n() { return backing; }, set n(v) { backing = v; } };
        let total = 0;
        for (let i = 0; i < 24; i++) {
            total += step(i % 7 === 0 ? acc : plain, 2);
            total += plain.n;
            total += ('n' in plain) ? 1 : 0;
            total += ('n' in acc) ? 1 : 0;
        }
        total;
    ";
    let cached = compile_js(source);
    let plain = compile_js(source);
    let mut budgets: Vec<usize> = (20..=120).collect();
    budgets.extend([200, 400, 800, 1600, 3200]);
    for budget in budgets {
        let with = cached.execute_value_with_property_cache(budget, true, false);
        let without = plain.execute_value_with_property_cache(budget, false, false);
        assert_eq!(
            format!("{:?}", with.result),
            format!("{:?}", without.result),
            "budget {budget}"
        );
    }
}

#[test]
fn trace_events_are_bounded_and_ordered() {
    let source = "
        function readX(o) { return o.x; }
        let plain = { x: 1 };
        let acc = { get x() { return 2; } };
        for (let i = 0; i < 8; i++) { readX(plain); readX(acc); }
        print('done');
    ";
    let run = run(source, true);
    assert!(run.result.is_ok(), "{:?}", run.result);
    assert!(run.events.len() <= jsc_rs::interpreter::MAX_TRACE_EVENTS);
    let first = &run.events[0];
    assert_eq!(first.kind, jsc_rs::inline_cache::AccessKind::Get);
    assert!(matches!(
        first.outcome,
        PropertyCacheOutcome::Hit(_) | PropertyCacheOutcome::Miss(_)
    ));
    assert!(
        run.events
            .iter()
            .any(|event| event.outcome == PropertyCacheOutcome::Miss(SlowReason::Accessor))
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const NATIVE_SCRIPT: &str = "
    function readX(o) { return o.x; }
    function writeX(o, v) { 'use strict'; o.x = v; return o.x; }
    let o = { x: 1 };
    let proto = { x: 7 };
    let child = Object.create(proto);
    let log = [];
    let acc = { get x() { log.push('g'); return 3; }, set x(v) { log.push('s' + v); } };
    let traps = 0;
    let proxy = new Proxy({ x: 2 }, { get(t, k) { traps++; return t[k]; }, set(t, k, v) { traps++; t[k] = v; return true; } });
    let sum = 0;
    for (let i = 0; i < 32; i++) {
        sum += readX(o) + writeX(o, i);
        sum += readX(child);
        sum += readX(acc);
        writeX(acc, i);
        sum += readX(proxy);
        writeX(proxy, i);
    }
    proto.x = 9;
    sum += readX(child);
    delete child.x;
    sum += String(readX(child)).length;
    let err = '';
    try { readX(null); } catch (e) { err = e.name + '|' + e.message; }
    print(sum, o.x, log.join(','), traps, err, ('x' in child), ('missing' in child), ('x' in o));
    sum;
";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn run_shell(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg("30s").arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run property cache shell")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn cached_and_uncached_scripts_match_the_native_shell() {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let expected = run_shell(&native, Some(&lib), NATIVE_SCRIPT);
    let rust = run_shell(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, NATIVE_SCRIPT);
    assert!(
        expected.status.success() && expected.stderr.is_empty(),
        "{:?}",
        expected.status
    );
    assert!(
        rust.status.success() && rust.stderr.is_empty(),
        "{:?}",
        rust.status
    );
    assert_eq!(rust.stdout, expected.stdout);
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_inlines_monomorphic_own_loads_across_mutation_gc_and_throws() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    // The hot loop itself has no calls, so the block compiles and its two
    // constant-key own loads execute on the native fast path. Every later
    // section mutates the receiver, runs GC, swaps in an accessor, a proxy or
    // a prototype-backed key, and must still match the interpreter exactly.
    let source = "
        function hot(o, n) {
            let x = 0;
            for (let i = 0; i < n; i++) x = (x + o.a + i + o.b) & 65535;
            return x;
        }
        let obj = { a: 7, b: 13 };
        let sum = 0;
        for (let r = 0; r < 64; r++) sum += hot(obj, 32);
        gc();
        fullGC();
        sum += hot(obj, 32);
        delete obj.b;
        sum += hot(obj, 32);
        obj.b = 13;
        sum += hot(obj, 32);
        let bCalls = 0;
        Object.defineProperty(obj, 'b', {
            get() { bCalls++; return 17; }, configurable: true
        });
        sum += hot(obj, 32);
        let err = '';
        let thrower = { b: 3, get a() { throw new Error('boom'); } };
        try { hot(thrower, 4); } catch (e) { err = e.name; }
        let traps = 0;
        let proxy = new Proxy({ a: 1, b: 2 }, {
            get(t, k) { traps++; return t[k]; }
        });
        sum += hot(proxy, 8);
        delete obj.b;
        Object.setPrototypeOf(obj, { b: 99 });
        sum += hot(obj, 32);
        print(sum, bCalls, err, traps, obj.a);
        sum + bCalls + traps;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);
    let stats = &run.stats;
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.property_cache_fast_hits >= 500, "{stats:?}");
    assert!(stats.property_cache_hits >= 500, "{stats:?}");
    assert!(stats.native_property_handoffs < 400, "{stats:?}");
    assert!(stats.property_cache_misses >= 1, "{stats:?}");

    // The native fast path charges one unit per inlined load, so a tight
    // budget must run out at exactly the same point as the interpreter.
    let budget_source = "
        function hot(o, n) {
            let x = 0;
            for (let i = 0; i < n; i++) x = (x + o.a + i + o.b) & 65535;
            return x;
        }
        let obj = { a: 7, b: 13 };
        let s = 0;
        for (var r = 0; r < 24; r++) s = (s + hot(obj, 8)) & 65535;
        gc();
        s = (s + hot(obj, 8)) & 65535;
        s;
    ";
    let budget_script = compile_js(budget_source);
    let mut low = 0usize;
    let mut high = 100_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if budget_script.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 200 && min_budget < 100_000);
    let mut budgets: Vec<usize> = (0..=140).collect();
    let mid_start = min_budget.saturating_sub(300);
    budgets.extend(mid_start..=min_budget + 5);
    for step_b in (140..mid_start).step_by(41) {
        budgets.push(step_b);
    }
    for budget in budgets {
        let interp = budget_script.execute_interpreted_value(budget);
        let jit =
            jsc_rs::baseline::execute_script_with_baseline(&budget_script, budget).map(|r| r.value);
        assert_eq!(
            jit, interp,
            "exact budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_inlines_polymorphic_own_loads_within_the_cache_bound() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    // Four receiver shapes stay inside the property cache's polymorphic
    // capacity, so the published table can revalidate the live shape at each
    // entry. A fifth shape overflows to the megamorphic fallback, and both
    // paths must still agree with the interpreter.
    let source = "
        function readK(o) {
            let x = 0;
            for (let i = 0; i < 16; i++) x = (x + o.k) & 65535;
            return x;
        }
        let shapes = [{ k: 1 }, { a: 0, k: 2 }, { b: 0, k: 3 }, { c: 0, k: 4 }];
        let sum = 0;
        for (let r = 0; r < 40; r++) {
            for (let s = 0; s < shapes.length; s++) sum += readK(shapes[s]);
        }
        let extra = { d: 0, e: 0, k: 5 };
        sum += readK(extra);
        sum += readK(extra);
        print(sum);
        sum;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);
    let stats = &run.stats;
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.property_cache_fast_hits >= 1000, "{stats:?}");
    assert!(
        stats.native_property_handoffs < stats.property_cache_fast_hits / 8,
        "polymorphic reads must stay inlined: {stats:?}"
    );
    assert!(stats.property_cache_invalidations >= 1, "{stats:?}");
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_publication_hit_rate_and_repeated_loads() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    // One receiver publication per native entry must serve every repeated
    // loop load. The block has two constant-key reads of the same key; the
    // per-entry hit count stays small while the inline hit count grows with
    // the loop trip count.
    let source = "
        function hot(o, n) {
            let x = 0;
            for (let i = 0; i < n; i++) x = (x + o.a + o.a) & 65535;
            return x;
        }
        let obj = { a: 3 };
        let sum = 0;
        for (let r = 0; r < 32; r++) sum += hot(obj, 32);
        print(sum);
        sum;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);
    let stats = &run.stats;
    assert!(stats.property_publication_sites >= 1, "{stats:?}");
    assert!(stats.property_publication_hits >= 1, "{stats:?}");
    assert!(stats.property_cache_fast_hits >= 100, "{stats:?}");
    assert!(
        stats.property_cache_fast_hits > stats.property_publication_hits * 4,
        "one publication must serve repeated loads: {stats:?}"
    );
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_native_scalar_stores_replay_before_exits() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    // A write-only hot loop has no same-key fast read, so the store plan is
    // provable. The ordered log is bounded and replays before the handoff
    // that occurs when it fills and before the function returns.
    let source = "
        function setX(o, n, v) {
            for (let i = 0; i < n; i++) o.x = v;
            return 0;
        }
        let obj = { x: 0 };
        for (let r = 0; r < 32; r++) setX(obj, 32, r);
        gc();
        setX(obj, 32, 77);
        print(obj.x);
        obj.x;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);
    let stats = &run.stats;
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.property_store_sites >= 1, "{stats:?}");
    assert!(stats.property_store_hits >= 1, "{stats:?}");
    assert!(stats.property_store_replays >= 1, "{stats:?}");
    assert!(stats.property_cache_fast_hits >= 1, "{stats:?}");
    assert!(
        stats.native_property_handoffs < 400,
        "the bounded log must amortize handoffs: {stats:?}"
    );
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_store_falls_back_for_accessors_proxies_and_read_only() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    let source = "
        let setterCalls = 0;
        let acc = { backing: 0, get x() { return this.backing; },
                    set x(v) { setterCalls++; this.backing = v; } };
        function put(o, v) { o.x = v; return 0; }
        for (let i = 0; i < 32; i++) put(acc, i);
        let traps = 0;
        let proxy = new Proxy({ x: 0 }, {
            set(t, k, v) { traps++; t[k] = v; return true; }
        });
        for (let i = 0; i < 32; i++) put(proxy, i);
        let ro = {};
        Object.defineProperty(ro, 'x', { value: 1, writable: false });
        let err = '';
        try { put(ro, 9); } catch (e) { err = e.name; }
        gc();
        print(setterCalls, traps, acc.backing, proxy.x, err);
        setterCalls + traps + acc.backing + proxy.x;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_store_alias_guard_keeps_same_key_reads_and_writes_on_handoff() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    // The block reads and writes the same key. A native store could not
    // prove the read was not an alias, so the store stays on the host path.
    let source = "
        function inc(o, n) {
            for (let i = 0; i < n; i++) o.x = o.x + 1;
            return o.x;
        }
        let obj = { x: 0 };
        for (let r = 0; r < 32; r++) inc(obj, 32);
        print(obj.x);
        obj.x;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);
    let stats = &run.stats;
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert_eq!(stats.property_store_sites, 0, "{stats:?}");
    assert_eq!(stats.property_store_replays, 0, "{stats:?}");
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_store_order_across_callbacks_gc_and_shape_changes() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    // A pending native store must be replayed before the call handoff so the
    // callback observes it. The final store is replayed before the return.
    let source = "
        let seen = '';
        function observe(o) { seen = seen + o.x + ','; }
        function step(o, n) {
            for (let i = 0; i < n; i++) {
                o.x = i;
                if ((i & 15) === 0) observe(o);
            }
        }
        let obj = { x: 0 };
        for (let r = 0; r < 64; r++) { seen = ''; step(obj, 16); }
        seen = '';
        step(obj, 64);
        let order = seen;
        gc();
        obj.y = 99;
        obj.x = 5;
        print(order, obj.x, obj.y);
        order + obj.x + obj.y;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);
    assert!(run.stats.compiled_blocks >= 1, "{:?}", run.stats);
    assert!(
        run.stats.property_store_replays >= 1,
        "store callbacks must observe replayed values: {:?}",
        run.stats
    );
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_store_revocation_and_budget_sweep() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    let source = "
        function put(o, v) { o.x = v; }
        let revocable = Proxy.revocable({ x: 0 }, {
            set(t, k, v) { t[k] = v; return true; }
        });
        for (let i = 0; i < 16; i++) put(revocable.proxy, i);
        revocable.revoke();
        let err = '';
        try { put(revocable.proxy, 1); } catch (e) { err = e.name; }
        let obj = { x: 0 };
        for (let i = 0; i < 16; i++) put(obj, i);
        obj.y = 1;
        for (let i = 0; i < 16; i++) put(obj, i + 10);
        print(err, obj.x, obj.y);
        err.length + obj.x + obj.y;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);

    let budget_source = "
        function setX(o, n, v) { for (let i = 0; i < n; i++) o.x = v; return 0; }
        let o = { x: 0 };
        for (var r = 0; r < 8; r++) setX(o, 80, r);
        o.x;
    ";
    let budget_script = compile_js(budget_source);
    let mut low = 0usize;
    let mut high = 200_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if budget_script.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 200 && min_budget < 200_000);
    let mut budgets: Vec<usize> = (0..=120).collect();
    budgets.extend(min_budget.saturating_sub(300)..=min_budget + 5);
    for budget in budgets {
        let interp = budget_script.execute_interpreted_value(budget);
        let jit =
            jsc_rs::baseline::execute_script_with_baseline(&budget_script, budget).map(|r| r.value);
        assert_eq!(
            jit, interp,
            "store budget mismatch at budget={budget} (min={min_budget})"
        );
    }
}

#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_store_survives_abrupt_completion() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;

    // The native store is replayed before the call that throws, so the
    // catch block observes the written value and the exception still wins.
    let source = "
        let err = new Error('stop');
        let caught = '';
        function boom() { throw err; }
        function fill(o, n) {
            for (let i = 0; i < n; i++) {
                o.x = i;
                if (i === n - 1) boom();
            }
        }
        let obj = { x: 0 };
        for (let r = 0; r < 64; r++) {
            try { fill(obj, 16); } catch (e) { caught = e.message; }
        }
        print(obj.x, caught);
        obj.x + caught.length;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 2_500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(jit_out, interp_out);
    assert!(run.stats.compiled_blocks >= 1, "{:?}", run.stats);
}

#[test]
fn own_data_shadows_proxy_prototype_and_survives_shape_change_and_gc() {
    let source = "
        function readOwn(o) { return o.own; }
        function readInherited(o) { return o.inherited; }
        function readMissing(o) { return o.missing; }
        function writeOwn(o, v) { o.own = v; return o.own; }
        function hasOwn(o) { return 'own' in o; }
        function hasInherited(o) { return 'inherited' in o; }
        let getTraps = 0, hasTraps = 0, setTraps = 0;
        let proxy = new Proxy({ inherited: 5, own: 5 }, {
            get(t, k) { getTraps++; return t[k]; },
            has(t, k) { hasTraps++; return k in t; },
            set(t, k, v) { setTraps++; t[k] = v; return true; }
        });
        let child = Object.create(proxy);
        // A plain assignment would only run the trap: the property has to be
        // defined to be the receiver's own.
        Object.defineProperty(child, 'own',
            { value: 7, writable: true, enumerable: true, configurable: true });
        child.other = 1;
        let sum = 0;
        for (let i = 0; i < 8; i++) {
            sum += readOwn(child);
            sum += writeOwn(child, i);
            sum += readInherited(child);
            if (readMissing(child) !== undefined) sum += 1000;
            if (!hasOwn(child)) sum += 1000;
            if (!hasInherited(child)) sum += 1000;
        }
        gc();
        fullGC();
        sum += readOwn(child);
        delete child.own;
        sum += readOwn(child) === 5 ? 1 : 0;
        sum += hasOwn(child) ? 0 : 1;
        gc();
        fullGC();
        sum += readOwn(child) === 5 ? 1 : 0;
        print(sum, getTraps, hasTraps, setTraps);
        sum + getTraps + hasTraps + setTraps;
    ";
    let run = assert_same_as_uncached(source);
    assert!(run.result.is_ok(), "{:?}", run.result);
    assert!(run.stats.fast_hits >= 8, "{:?}", run.stats);
    assert!(
        run.stats.slow(SlowReason::StaleSnapshot) >= 1,
        "inherited and missing reads through a proxy must fall back: {:?}",
        run.stats
    );
    let (cached, output) = run_output(source, true);
    assert!(cached.result.is_ok(), "{:?}", cached.result);
    let line = output
        .last()
        .expect("printed line")
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ");
    // As the pinned shell prints it: inherited reads and `in` reach the traps,
    // the deleted own property is read from the proxy, and only the write of
    // `other` runs the set trap. Writes of own data run none.
    assert_eq!(line, "105 18 9 1");
}
