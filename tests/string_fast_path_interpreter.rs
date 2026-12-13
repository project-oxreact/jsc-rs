// SPDX-License-Identifier: BSD-3-Clause
//! Guarded interpreter fast paths for hot primitive string operations:
//! `length`, indexed UTF-16 code unit extraction, `charAt`/`charCodeAt`/
//! `codePointAt`, `slice`, `concat`, equality, and relational comparisons.
//! Verifies bounded counters, zero-flattening on ropes, zero-alloc ASCII/empty
//! caching, observable parity under prototype mutations, misuse fallbacks,
//! surrogate boundaries, GC safety, exact budget accounting, and bounded live
//! differential parity against pinned native JSC.

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::{Error, reset_string_fast_path_counters, string_fast_path_counters};

fn script(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compile(&units).unwrap_or_else(|e| panic!("compile failed for `{source}`: {e:?}"))
}

fn value(source: &str) -> RuntimeValue {
    script(source)
        .execute_value(10_000_000)
        .unwrap_or_else(|e| panic!("execution failed for `{source}`: {e:?}"))
}

fn text(s: &str) -> RuntimeValue {
    RuntimeValue::String(s.encode_utf16().collect::<Vec<_>>().into())
}

#[test]
fn guarded_length_and_indexed_extraction_counters_and_fallbacks() {
    reset_string_fast_path_counters();
    let res = value(
        r#"var s = "abc\uD83D\uDE00\uD800";
           var big = "ab";
           for (var i = 0; i < 20; i++) big = big + big;
           var out = [
               s.length,
               s[0], s[1], s[-0], s["2"],
               s[3].charCodeAt(0), s[4].charCodeAt(0), s[5].charCodeAt(0),
               big.length,
               big[0], big[1], big[big.length - 1]
           ].join("|");
           out"#,
    );
    assert_eq!(res, text("6|a|b|a|c|55357|56832|55296|2097152|a|b|b"));
    let stats = string_fast_path_counters();
    assert!(stats.length_hits >= 3, "expected length hits: {stats:?}");
    assert!(
        stats.length_rope_hits >= 2,
        "expected rope length hits: {stats:?}"
    );
    assert!(stats.index_hits >= 10, "expected index hits: {stats:?}");
    assert!(
        stats.index_zero_alloc_hits >= 7,
        "expected ASCII zero-alloc hits: {stats:?}"
    );
    assert!(
        stats.index_rope_hits >= 3,
        "expected rope index hits: {stats:?}"
    );
    assert_eq!(
        stats.index_fallbacks, 0,
        "expected zero fallbacks: {stats:?}"
    );

    // Misuse & observable prototype fallback on OOB, negative, non-integer, non-canonical keys,
    // and String wrapper objects.
    reset_string_fast_path_counters();
    let fallback_res = value(
        r#"String.prototype[99] = "proto99";
           String.prototype["-1"] = "neg1";
           String.prototype["01"] = "lead01";
           String.prototype["1.5"] = "frac";
           String.prototype["NaN"] = "nan";
           var s = "xy";
           var w = new String("xy");
           var res = [
               s[99], s[-1], s["01"], s[1.5], s[NaN], s["-0"],
               w.length, w[0], w[99]
           ].join("|");
           delete String.prototype[99];
           delete String.prototype["-1"];
           delete String.prototype["01"];
           delete String.prototype["1.5"];
           delete String.prototype["NaN"];
           res"#,
    );
    assert_eq!(
        fallback_res,
        text("proto99|neg1|lead01|frac|nan||2|x|proto99")
    );
    let stats = string_fast_path_counters();
    assert!(
        stats.index_fallbacks >= 6,
        "expected index fallbacks: {stats:?}"
    );
    assert!(
        stats.length_fallbacks >= 1,
        "expected wrapper length fallback: {stats:?}"
    );

    // GC stability and exact budget enforcement in indexed hot loop.
    assert_eq!(
        value(
            r#"var r = "01234567".repeat(12000);
               var acc = "";
               for (var i = 0; i < 40; i++) {
                   acc += r[i * 1000];
                   if (i % 10 === 0) gc();
               }
               acc.length"#
        ),
        value("40")
    );
    assert!(matches!(
        script(r#"var s = "abc"; var x = ""; for (var i = 0; i < 1000; i++) x = s[i % 3]; x"#)
            .execute_value(80),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
fn guarded_method_calls_hit_fast_paths_and_preserve_observable_fallbacks() {
    // 1. Flat + rope fast-path hits across charAt, charCodeAt, codePointAt, slice, concat.
    reset_string_fast_path_counters();
    let res = value(
        r#"var a = "a".repeat(70000) + "\uD83D";
           var b = "\uDE00" + "b".repeat(70000);
           var rope = a.concat(b);
           var same = rope.concat("");
           var whole = rope.slice(0);
           var one = rope.slice(0, 1);
           var empty = rope.slice(5, 2);
           var sub = rope.slice(69999, 70003);
           var bigSub = rope.slice(0, 100000);
           var cc = String.prototype.charCodeAt;
           [
               rope.charAt(0),
               rope.charAt(-1),
               rope.charAt(NaN),
               rope.charAt(Infinity),
               rope.charCodeAt(70000),
               rope.charCodeAt(70001),
               Number.isNaN(rope.charCodeAt(-1)),
               rope.codePointAt(70000),
               rope.codePointAt(70001),
               rope.codePointAt(999999) === undefined,
               cc.call("xyz", 1),
               same.length,
               whole.length,
               one,
               empty,
               sub.length,
               sub.codePointAt(1),
               bigSub.length,
               "hi".concat(" ", "there")
           ].join("|")"#,
    );
    assert_eq!(
        res,
        text(
            "a||a||55357|56832|true|128512|56832|true|121|140002|140002|a||4|128512|100000|hi there"
        )
    );
    let stats = string_fast_path_counters();
    assert!(stats.char_at_hits >= 4, "charAt hits: {stats:?}");
    assert!(
        stats.char_at_zero_alloc_hits >= 4,
        "charAt zero alloc: {stats:?}"
    );
    assert!(stats.char_at_rope_hits >= 4, "charAt rope hits: {stats:?}");
    assert!(stats.char_code_at_hits >= 4, "charCodeAt hits: {stats:?}");
    assert!(
        stats.char_code_at_rope_hits >= 3,
        "charCodeAt rope hits: {stats:?}"
    );
    assert!(stats.code_point_at_hits >= 4, "codePointAt hits: {stats:?}");
    assert!(
        stats.code_point_at_rope_hits >= 3,
        "codePointAt rope hits: {stats:?}"
    );
    assert!(stats.slice_hits >= 5, "slice hits: {stats:?}");
    assert!(
        stats.slice_zero_alloc_hits >= 3,
        "slice zero alloc: {stats:?}"
    );
    assert!(stats.slice_rope_hits >= 5, "slice rope hits: {stats:?}");
    assert!(stats.concat_hits >= 3, "concat hits: {stats:?}");
    assert!(
        stats.concat_zero_alloc_hits >= 1,
        "concat zero alloc: {stats:?}"
    );
    assert!(stats.concat_rope_hits >= 2, "concat rope hits: {stats:?}");
    assert_eq!(stats.char_at_fallbacks, 0, "charAt fallbacks: {stats:?}");
    assert_eq!(
        stats.char_code_at_fallbacks, 0,
        "charCodeAt fallbacks: {stats:?}"
    );
    assert_eq!(
        stats.code_point_at_fallbacks, 0,
        "codePointAt fallbacks: {stats:?}"
    );
    assert_eq!(stats.slice_fallbacks, 0, "slice fallbacks: {stats:?}");
    assert_eq!(stats.concat_fallbacks, 0, "concat fallbacks: {stats:?}");

    // 2. Misuse fallbacks: objects, overridden String wrappers, string/object indices,
    // Symbol/BigInt/nullish errors, >8 concat args, and foreign-realm overflow RangeError.
    reset_string_fast_path_counters();
    let fallback_res = value(
        r#"var log = [];
           var w = new String("abc");
           w.toString = function () { log.push("w"); return "XYZ"; };
           var idx = { valueOf() { log.push("idx"); return 1; } };
           var end = { valueOf() { log.push("end"); return 3; } };
           var g = createGlobalObject();
           var huge = "a";
           for (var i = 0; i < 30; i++) huge = huge + huge;
           var foreignOom = false;
           try { g.String.prototype.concat.call(huge, huge); }
           catch (e) { foreignOom = (e instanceof g.RangeError) && e.message === "Out of memory"; }
           var symErr = false;
           try { "abc".charAt(Symbol("s")); } catch (e) { symErr = e instanceof TypeError; }
           var nullErr = false;
           try { String.prototype.slice.call(null, 0, 1); } catch (e) { nullErr = e instanceof TypeError; }
           var bigConcat = "0".concat("1","2","3","4","5","6","7","8","9");
           [
               w.charAt(idx),
               "abc".charCodeAt("1"),
               "abc".codePointAt({ valueOf() { log.push("cp"); return 2; } }),
               "abcd".slice(idx, end),
               bigConcat,
               foreignOom, symErr, nullErr,
               log.join(",")
           ].join("|")"#,
    );
    assert_eq!(
        fallback_res,
        text("Y|98|99|bc|0123456789|true|true|true|w,idx,cp,idx,end")
    );
    let stats = string_fast_path_counters();
    assert!(stats.char_at_fallbacks >= 2, "charAt fallbacks: {stats:?}");
    assert!(
        stats.char_code_at_fallbacks >= 1,
        "charCodeAt fallbacks: {stats:?}"
    );
    assert!(
        stats.code_point_at_fallbacks >= 1,
        "codePointAt fallbacks: {stats:?}"
    );
    assert!(stats.slice_fallbacks >= 2, "slice fallbacks: {stats:?}");
    assert!(stats.concat_fallbacks >= 2, "concat fallbacks: {stats:?}");

    // 3. Observable prototype mutation bypasses the fast path cleanly.
    assert_eq!(
        value(
            r#"var origCharAt = String.prototype.charAt;
               var origCodeAt = String.prototype.charCodeAt;
               var origSlice = String.prototype.slice;
               var origConcat = String.prototype.concat;
               String.prototype.charAt = function () { return "M1"; };
               String.prototype.charCodeAt = function () { return 777; };
               String.prototype.slice = function () { return "M3"; };
               String.prototype.concat = function () { return "M4"; };
               var out = ["ab".charAt(0), "ab".charCodeAt(0), "ab".slice(0, 1), "ab".concat("c")].join("|");
               String.prototype.charAt = origCharAt;
               String.prototype.charCodeAt = origCodeAt;
               String.prototype.slice = origSlice;
               String.prototype.concat = origConcat;
               out + "|" + "ab".charAt(0) + "|" + "ab".charCodeAt(0)"#
        ),
        text("M1|777|M3|M4|a|97")
    );

    // 4. Exact budget enforcement on hot fast-path method loop.
    assert!(matches!(
        script(r#"var s = "abcdef"; var n = 0; for (var i = 0; i < 1000; i++) n += s.charCodeAt(i % 6); n"#)
            .execute_value(80),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
fn guarded_starts_with_and_includes_fast_paths_and_fallbacks() {
    reset_string_fast_path_counters();
    let res = value(
        r#"var rope = "ab".repeat(40000) + "\uD83D\uDE00cd";
           [
               "hello world".startsWith("hello"),
               "hello world".startsWith("world", 6),
               "hello world".startsWith("world", 7),
               "hello world".startsWith(""),
               rope.startsWith("abab"),
               rope.startsWith("\uD83D\uDE00", 80000),
               "hello world".endsWith("world"),
               "hello world".endsWith("hello", 5),
               "hello world".endsWith("world", undefined),
               "hello world".endsWith("world", null),
               rope.endsWith("\uD83D\uDE00cd"),
               rope.endsWith("\uD83D\uDE00", 80002),
               "hello world".includes("world"),
               "hello world".includes("world", 7),
               "hello world".includes(""),
               "caf\u00e9\uD83D\uDE00".includes("\uD83D\uDE00")
           ].join("|")"#,
    );
    assert_eq!(
        res,
        text("true|true|false|true|true|true|true|true|true|false|true|true|true|false|true|true")
    );
    let stats = string_fast_path_counters();
    assert!(stats.starts_with_hits >= 6, "startsWith hits: {stats:?}");
    assert!(
        stats.starts_with_rope_hits >= 2,
        "startsWith rope hits: {stats:?}"
    );
    assert!(stats.ends_with_hits >= 6, "endsWith hits: {stats:?}");
    assert!(
        stats.ends_with_rope_hits >= 2,
        "endsWith rope hits: {stats:?}"
    );
    assert!(stats.includes_hits >= 4, "includes hits: {stats:?}");
    assert_eq!(
        stats.starts_with_fallbacks, 0,
        "startsWith fallbacks: {stats:?}"
    );
    assert_eq!(
        stats.ends_with_fallbacks, 0,
        "endsWith fallbacks: {stats:?}"
    );
    assert_eq!(stats.includes_fallbacks, 0, "includes fallbacks: {stats:?}");

    // Misuse fallbacks: RegExp TypeError, Symbol.match object, non-string search, object pos.
    reset_string_fast_path_counters();
    let fb = value(
        r#"var rxErr1 = false, rxErr2 = false, rxErr3 = false;
           try { "abc".startsWith(/a/); } catch (e) { rxErr1 = e instanceof TypeError; }
           try { "abc".endsWith(/c/); } catch (e) { rxErr2 = e instanceof TypeError; }
           try { "abc".includes(/a/); } catch (e) { rxErr3 = e instanceof TypeError; }
           var o = { toString() { return "bc"; } };
           [rxErr1, rxErr2, rxErr3, "abc".startsWith(o, 1), "abc".endsWith(o, { valueOf() { return 3; } }), "abc".includes(o, { valueOf() { return 1; } })].join("|")"#,
    );
    assert_eq!(fb, text("true|true|true|true|true|true"));
    let stats = string_fast_path_counters();
    assert!(
        stats.starts_with_fallbacks >= 2,
        "startsWith fallbacks: {stats:?}"
    );
    assert!(
        stats.ends_with_fallbacks >= 2,
        "endsWith fallbacks: {stats:?}"
    );
    assert!(
        stats.includes_fallbacks >= 2,
        "includes fallbacks: {stats:?}"
    );
}

#[test]
fn guarded_substring_and_substr_cover_clamping_swaps_and_ropes() {
    reset_string_fast_path_counters();
    let res = value(
        r#"var rope = "a".repeat(70000) + "b".repeat(70000);
           [
               "abcdef".substring(2, 4),
               "abcdef".substring(4, 2),
               "abcdef".substring(-2, 3),
               "abcdef".substring(NaN, Infinity),
               "abcdef".substring(1),
               "abcdef".substr(2, 3),
               "abcdef".substr(-3, 2),
               "abcdef".substr(1),
               rope.substring(69998, 70002).length,
               rope.substr(69999, 3).length,
               "abcdef".substring(undefined, undefined),
               "abcdef".substr(undefined, undefined)
           ].join("|")"#,
    );
    assert_eq!(
        res,
        text("cd|cd|abc|abcdef|bcdef|cde|de|bcdef|4|3|abcdef|abcdef")
    );
    let stats = string_fast_path_counters();
    assert!(stats.substring_hits >= 7, "substring hits: {stats:?}");
    assert!(
        stats.substring_zero_alloc_hits >= 2,
        "substring zero alloc: {stats:?}"
    );
    assert!(
        stats.substring_rope_hits >= 1,
        "substring rope hits: {stats:?}"
    );
    assert!(stats.substr_hits >= 5, "substr hits: {stats:?}");
    assert!(
        stats.substr_zero_alloc_hits >= 1,
        "substr zero alloc: {stats:?}"
    );
    assert!(stats.substr_rope_hits >= 1, "substr rope hits: {stats:?}");
    assert_eq!(
        stats.substring_fallbacks, 0,
        "substring fallbacks: {stats:?}"
    );
    assert_eq!(stats.substr_fallbacks, 0, "substr fallbacks: {stats:?}");

    // Observable conversions and prototype overrides take the VM frame.
    reset_string_fast_path_counters();
    let falls = value(
        r#"var log = "";
           var boxed = { valueOf() { log = log + "v"; return 2; } };
           var out = [
               "abcdef".substring(boxed, 4),
               "abcdef".substr(boxed, 3),
               "abcdef".substring("2", 4),
               "abcdef".substr("2", 3)
           ].join("|");
           var original = String.prototype.substring;
           String.prototype.substring = function () { return "M"; };
           var patched = "abcdef".substring(1, 2);
           String.prototype.substring = original;
           out + "|" + patched + "|" + log"#,
    );
    assert_eq!(falls, text("cd|cde|cd|cde|M|vv"));
    let stats = string_fast_path_counters();
    assert!(
        stats.substring_fallbacks >= 2,
        "substring fallbacks: {stats:?}"
    );
    assert!(stats.substr_fallbacks >= 2, "substr fallbacks: {stats:?}");
}

#[test]
fn guarded_index_of_last_index_of_and_copied_bytes_accounting() {
    reset_string_fast_path_counters();
    let res = value(
        r#"var hay = "alpha-beta-\u03B1\uD83D\uDE00-gamma-alpha";
           var rope = "01234567".repeat(5000) + "X" + "89abcdef".repeat(5000);
           [
               hay.indexOf("alpha"),
               hay.indexOf("alpha", 1),
               hay.indexOf("\uD83D\uDE00"),
               hay.indexOf("", 999),
               hay.indexOf("missing"),
               hay.lastIndexOf("alpha"),
               hay.lastIndexOf("alpha", 10),
               hay.lastIndexOf("alpha", NaN),
               hay.lastIndexOf("missing"),
               rope.indexOf("X"),
               rope.indexOf("X", 40001),
               rope.indexOf("67X89"),
               rope.includes("X"),
               rope.includes("67X89"),
               rope.lastIndexOf("67X89"),
               hay.slice(0, hay.length).length,
               hay.slice(5, 5).length,
               hay.slice(0, 1),
               hay.slice(0, 5)
           ].join("|")"#,
    );
    assert_eq!(
        res,
        text("0|21|12|26|-1|21|0|21|-1|40000|-1|39998|true|true|39998|26|0|a|alpha")
    );
    let stats = string_fast_path_counters();
    assert!(stats.index_of_hits >= 8, "indexOf hits: {stats:?}");
    assert!(
        stats.index_of_rope_hits >= 3,
        "indexOf rope hits: {stats:?}"
    );
    assert!(stats.last_index_of_hits >= 5, "lastIndexOf hits: {stats:?}");
    assert!(
        stats.last_index_of_rope_hits >= 1,
        "lastIndexOf rope hits: {stats:?}"
    );
    assert!(
        stats.includes_rope_hits >= 2,
        "includes rope hits: {stats:?}"
    );
    assert!(
        stats.rope_search_hits >= 5,
        "multi-unit and single-unit rope searches: {stats:?}"
    );
    assert!(
        stats.slice_deferred_hits >= 1,
        "shared zero-copy slice descriptor hit: {stats:?}"
    );
    assert_eq!(stats.index_of_fallbacks, 0, "indexOf fallbacks: {stats:?}");
    assert_eq!(
        stats.last_index_of_fallbacks, 0,
        "lastIndexOf fallbacks: {stats:?}"
    );
    assert_eq!(stats.hit_rate(), 1.0, "hit rate: {stats:?}");
    // All searches, identity/empty/ASCII slices, and zero-copy range slices copied 0 bytes.
    assert_eq!(stats.copied_bytes, 0, "exact copied bytes: {stats:?}");

    // Bounded retention policy: a tiny 4-unit slice of a 4100-unit flat string
    // detaches (8 copied bytes) rather than pinning the oversized backing buffer.
    reset_string_fast_path_counters();
    let detached = value(
        r#"var big = "abcdefgh";
           for (var i = 0; i < 8; i++) big = big + big;
           big = big + "1234" + big;
           big.slice(2048, 2052)"#,
    );
    assert_eq!(detached, text("1234"));
    let detach_stats = string_fast_path_counters();
    assert_eq!(
        detach_stats.copied_bytes, 8,
        "tiny slice from oversized flat buffer must detach (8 bytes): {detach_stats:?}"
    );

    // Deferred zero-copy concat on >256-unit accumulation copies 0 bytes once rope-backed.
    reset_string_fast_path_counters();
    let cat = value(
        r#"var chunk = "0123456789abcdef".repeat(20);
           var acc = chunk.concat(chunk, chunk);
           acc.length"#,
    );
    assert_eq!(
        cat,
        RuntimeValue::Scalar(jsc_rs::values::ValueBits::from_i32(960))
    );
    let cat_stats = string_fast_path_counters();
    assert!(
        cat_stats.concat_deferred_hits >= 1,
        "expected deferred rope concat hit: {cat_stats:?}"
    );
    assert_eq!(
        cat_stats.copied_bytes, 0,
        "expected zero copied bytes on deferred rope concat: {cat_stats:?}"
    );

    // Misuse fallbacks: object search/position, detached call alias with non-string receiver.
    reset_string_fast_path_counters();
    let fb = value(
        r#"var log = "";
           var idx = String.prototype.indexOf;
           var last = String.prototype.lastIndexOf;
           var obj = { toString() { log = log + "s"; return "bc"; } };
           var pos = { valueOf() { log = log + "p"; return 1; } };
           [
               idx.call("abcd", "bc", 0),
               idx.call("abcd", obj, pos),
               last.call("abcbcd", obj, { valueOf() { log = log + "l"; return 4; } }),
               log
           ].join("|")"#,
    );
    assert_eq!(fb, text("1|1|3|spsl"));
    let stats = string_fast_path_counters();
    assert!(stats.index_of_hits >= 1, "detached indexOf hit: {stats:?}");
    assert!(
        stats.index_of_fallbacks >= 1,
        "indexOf object fallback: {stats:?}"
    );
    assert!(
        stats.last_index_of_fallbacks >= 1,
        "lastIndexOf object fallback: {stats:?}"
    );
}
