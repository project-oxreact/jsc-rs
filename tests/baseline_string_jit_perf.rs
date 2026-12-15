// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

#![cfg(feature = "baseline-jit")]

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod x86_64_string_perf {
    use jsc_rs::baseline::{BaselineStats, BaselineTier, execute_script_with_baseline};
    use jsc_rs::compiler::compile;
    use jsc_rs::interpreter::{self, reset_string_fast_path_counters, string_fast_path_counters};
    use std::process::Command;
    use std::time::Instant;

    fn compile_js(source: &str) -> jsc_rs::compiler::Script {
        let utf16: Vec<u16> = source.encode_utf16().collect();
        compile(&utf16).expect("compile js")
    }

    struct PerfWorkload {
        name: &'static str,
        source: &'static str,
        budget: usize,
    }

    const WORKLOADS: &[PerfWorkload] = &[
        PerfWorkload {
            name: "utf16_and_rope_indexing",
            source: r#"
                function scanIndex(ascii, utf16, rope, reps) {
                    var n = 0;
                    for (var i = 0; i < reps; i++) {
                        var a = ascii[i & 15];
                        var u = utf16[i & 3];
                        var r = rope[(i * 131) & 65535];
                        n = n + ascii.length + utf16.length + rope.length
                            + a.length + u.length + r.length;
                    }
                    return n;
                }
                var ascii = "0123456789abcdef";
                var utf16 = "\u03B1\uD83D\uDE00\u03B2";
                var rope = "abcd\u03B1\uD83D\uDE00!";
                for (var d = 0; d < 13; d++) rope = rope + rope;
                var total = 0;
                for (var k = 0; k < 60; k++) {
                    total = total + scanIndex(ascii, utf16, rope, 120);
                }
                total;
            "#,
            budget: 8_000_000,
        },
        PerfWorkload {
            name: "string_equality_and_relational",
            source: r#"
                function scanCmp(a, b, c, u1, u2, ropeShort, ropeLong, reps) {
                    var score = 0;
                    for (var i = 0; i < reps; i++) {
                        if (a === b) score = score + 1;
                        if (a !== c) score = score + 2;
                        if (a < c) score = score + 4;
                        if (c > a) score = score + 8;
                        if (u1 < u2) score = score + 16;
                        if (u2 >= u1) score = score + 32;
                        if (ropeShort === ropeShort) score = score + 64;
                        if (ropeShort !== ropeLong) score = score + 128;
                    }
                    return score;
                }
                var a = "prefix-0001-alpha";
                var b = "prefix-" + "0001-alpha";
                var c = "prefix-0001-beta";
                var u1 = "z\u03B1\uD83D\uDE00";
                var u2 = "z\u03B1\uD83D\uDE01";
                var ropeShort = "rs";
                for (var r = 0; r < 6; r++) ropeShort = ropeShort + ropeShort;
                var ropeLong = ropeShort + "x";
                var total = 0;
                for (var k = 0; k < 60; k++) {
                    total = total + scanCmp(a, b, c, u1, u2, ropeShort, ropeLong, 120);
                }
                total;
            "#,
            budget: 8_000_000,
        },
        PerfWorkload {
            name: "char_code_at_char_at_and_code_point_at",
            source: r#"
                function scanChars(flat, rope, reps) {
                    var acc = 0;
                    for (var i = 0; i < reps; i++) {
                        var idx = i & 7;
                        var ch = flat.charAt(idx);
                        acc = acc + flat.charCodeAt(idx) + flat.codePointAt(idx)
                            + ch.length + rope.charCodeAt((i * 97) & 65535)
                            + rope.codePointAt(((i * 97) & 65528) + 5);
                    }
                    return acc;
                }
                var flat = "ab\u03B1\uD83D\uDE00xy!";
                var rope = "01234\uD83D\uDE00!";
                for (var d = 0; d < 13; d++) rope = rope + rope;
                var total = 0;
                for (var k = 0; k < 60; k++) {
                    total = total + scanChars(flat, rope, 100);
                }
                total;
            "#,
            budget: 8_000_000,
        },
        PerfWorkload {
            name: "starts_with_and_ends_with",
            source: r#"
                function scanAffixes(hay, pre, mid, suf, uni, pos, endPos, reps) {
                    var hits = 0;
                    for (var i = 0; i < reps; i++) {
                        if (hay.startsWith(pre)) hits = hits + 1;
                        if (hay.startsWith(mid, pos)) hits = hits + 2;
                        if (hay.endsWith(suf)) hits = hits + 4;
                        if (hay.endsWith(uni, endPos)) hits = hits + 8;
                        if (hay.startsWith("nope")) hits = hits + 16;
                        if (hay.endsWith("nope")) hits = hits + 32;
                    }
                    return hits;
                }
                var hay = "alpha-beta-\u03B1\uD83D\uDE00-gamma-delta";
                var total = 0;
                for (var k = 0; k < 60; k++) {
                    total = total + scanAffixes(hay, "alpha-", "beta-", "-delta", "\uD83D\uDE00", 6, 14, 100);
                }
                total;
            "#,
            budget: 8_000_000,
        },
        PerfWorkload {
            name: "rope_prefix_and_suffix",
            source: r#"
                function scanRopeAffix(r, pre, mid, suf, endPos, reps) {
                    var hits = 0;
                    for (var i = 0; i < reps; i++) {
                        if (r.startsWith(pre)) hits = hits + 1;
                        if (r.startsWith(mid, 6)) hits = hits + 2;
                        if (r.endsWith(suf)) hits = hits + 4;
                        if (r.endsWith(mid, endPos)) hits = hits + 8;
                        if (r.startsWith("nope", 6)) hits = hits + 16;
                    }
                    return hits;
                }
                var rope = "012345\uD83D" + "\uDE0089abcd";
                for (var d = 0; d < 12; d++) rope = rope + rope;
                rope = rope + "-TAIL!";
                var total = 0;
                for (var k = 0; k < 60; k++) {
                    total = total + scanRopeAffix(rope, "012345\uD83D\uDE0089", "\uD83D\uDE0089ab", "abcd-TAIL!", 12, 100);
                }
                total;
            "#,
            budget: 8_000_000,
        },
        PerfWorkload {
            name: "latin1_utf16_index_of_and_includes",
            source: r#"
                function scanFind(hay, single, multi, uni, pos, reps) {
                    var acc = 0;
                    for (var i = 0; i < reps; i++) {
                        acc = acc + hay.indexOf(single);
                        acc = acc + hay.indexOf(multi, pos);
                        acc = acc + hay.indexOf(uni);
                        if (hay.includes(single, pos)) acc = acc + 10;
                        if (hay.includes(multi, pos)) acc = acc + 20;
                        if (hay.includes("missing")) acc = acc + 40;
                    }
                    return acc;
                }
                var hay = "A\u0141-alpha-beta-\u03B1\uD83D\uDE00-gamma-delta";
                var total = 0;
                for (var k = 0; k < 60; k++) {
                    total = total + scanFind(hay, "-", "gamma", "\uD83D\uDE00", 6, 100);
                }
                total;
            "#,
            budget: 10_000_000,
        },
        PerfWorkload {
            name: "zero_copy_substring_and_substr",
            source: r#"
                function scanSlices(flat, rope, reps) {
                    var acc = 0;
                    for (var i = 0; i < reps; i++) {
                        var idx = i & 7;
                        var s1 = flat.substring(0, flat.length);
                        var s2 = flat.substring(idx, idx);
                        var s3 = flat.substring(idx, idx + 1);
                        var s4 = flat.substr(-1, 1);
                        var r1 = rope.substring(0, rope.length);
                        var r2 = rope.substring(idx, idx + 1);
                        acc = acc + s1.length + s2.length + s3.length + s4.length + r1.length + r2.length;
                    }
                    return acc;
                }
                var flat = "ab\u03B1\uD83D\uDE00xy!";
                var rope = "0123\u03B1\uD83D\uDE00!";
                for (var d = 0; d < 12; d++) rope = rope + rope;
                var total = 0;
                for (var k = 0; k < 60; k++) {
                    total = total + scanSlices(flat, rope, 100);
                }
                total;
            "#,
            budget: 10_000_000,
        },
        PerfWorkload {
            name: "deferred_slicing_and_slice_consume",
            source: r#"
                function sliceAndConsume(flat, rope, reps) {
                    var acc = 0;
                    for (var i = 0; i < reps; i++) {
                        var off = i & 7;
                        var a = flat.substring(off + 1, off + 17);
                        var b = flat.substr(off + 2, 14);
                        var c = rope.substring(off + 2, off + 18);
                        acc = acc + a.length + b.length + c.length + a.charCodeAt(3);
                        if (flat.startsWith(a, off + 1)) acc = acc + 1;
                        if (a === b) acc = acc + 2;
                        acc = acc + flat.indexOf(b, off);
                    }
                    return acc;
                }
                var flat = "0123456789-alpha-\u03B1\uD83D\uDE00-beta-gamma-delta-omega";
                var rope = ("0123\uD83D" + "\uDE00456789") + "-abcdefghij-klmnopqr";
                for (var d = 0; d < 4; d++) rope = rope + rope;
                var total = 0;
                for (var k = 0; k < 32; k++) {
                    total = total + sliceAndConsume(flat, rope, 48);
                }
                total;
            "#,
            budget: 8_000_000,
        },
        PerfWorkload {
            name: "bounded_loop_concat_op_add_and_concat",
            source: r#"
                function buildLoop(piece, sep, reps) {
                    var acc = "";
                    var lenSum = 0;
                    for (var i = 0; i < reps; i++) {
                        acc = acc + piece;
                        acc = acc.concat(sep, "");
                        var id = "" + piece;
                        lenSum = lenSum + id.length;
                    }
                    return acc.length + lenSum;
                }
                var piece = "0123456789abcdef\u03B1\uD83D\uDE00";
                var total = 0;
                for (var k = 0; k < 32; k++) {
                    total = total + buildLoop(piece, "-", 48);
                }
                total;
            "#,
            budget: 8_000_000,
        },
        PerfWorkload {
            name: "mixed_utf16_and_rope_search",
            source: r#"
                function searchRope(rope, single, pair, multi, slicedNeedle, reps) {
                    var acc = 0;
                    for (var i = 0; i < reps; i++) {
                        acc = acc + rope.indexOf(single, 0);
                        acc = acc + rope.indexOf(pair, 4);
                        acc = acc + rope.indexOf(multi, 2);
                        acc = acc + rope.indexOf(slicedNeedle, 0);
                        if (rope.includes(pair, 4)) acc = acc + 10;
                        if (rope.includes(multi, 2)) acc = acc + 20;
                        if (rope.includes("missing", 0)) acc = acc + 40;
                    }
                    return acc;
                }
                var p1 = "alpha-\u0141\uD83D";
                var p2 = "\uDE00-beta-\u03B1-gamma-";
                var rope = p1 + p2;
                for (var d = 0; d < 3; d++) rope = rope + rope;
                rope = rope + "Z-end";
                var slicedNeedle = "xx\uD83D\uDE00-betayy".substring(2, 9);
                var total = 0;
                for (var k = 0; k < 32; k++) {
                    total = total + searchRope(rope, "Z", "\uD83D\uDE00", "\uD83D\uDE00-beta-\u03B1", slicedNeedle, 48);
                }
                total;
            "#,
            budget: 8_000_000,
        },
    ];

    #[test]
    fn hot_string_workloads_stay_native_and_report_bounded_timing() {
        for workload in WORKLOADS {
            let interp_script = compile_js(workload.source);
            let jit_script = compile_js(workload.source);

            reset_string_fast_path_counters();
            let t0 = Instant::now();
            let expected = interp_script
                .execute_interpreted_value(workload.budget)
                .expect("interpreter run");
            let interp_elapsed = t0.elapsed();
            let interp_counters = string_fast_path_counters();

            reset_string_fast_path_counters();
            let t1 = Instant::now();
            let run =
                execute_script_with_baseline(&jit_script, workload.budget).expect("baseline run");
            let baseline_elapsed = t1.elapsed();
            let baseline_counters = string_fast_path_counters();

            assert_eq!(
                run.value, expected,
                "result mismatch on workload {}",
                workload.name
            );
            assert!(
                run.stats.compiled_blocks >= 1,
                "expected compiled block on {}: {:?}",
                workload.name,
                run.stats
            );
            assert!(
                run.stats.native_entries >= 1 || run.stats.native_osr_entries >= 1,
                "expected warmed native entry on {}: {:?}",
                workload.name,
                run.stats
            );
            assert_eq!(
                run.stats.native_call_handoffs, 0,
                "expected zero call handoffs on {}: {:?}",
                workload.name, run.stats
            );
            assert_eq!(
                run.stats.slow_exits, 0,
                "expected zero slow exits on {}: {:?}",
                workload.name, run.stats
            );
            let uses_deferred_handoffs = matches!(
                workload.name,
                "deferred_slicing_and_slice_consume" | "bounded_loop_concat_op_add_and_concat"
            );
            if uses_deferred_handoffs {
                assert!(
                    run.stats.native_property_handoffs > 0,
                    "expected deferred string handoffs on {}: {:?}",
                    workload.name,
                    run.stats
                );
                assert_eq!(
                    run.stats.native_property_resumes, run.stats.native_property_handoffs,
                    "expected every deferred string handoff to resume natively on {}: {:?}",
                    workload.name, run.stats
                );
                assert_eq!(
                    run.stats.string_guarded_hit_rate(),
                    1.0,
                    "expected 100% guarded string hit rate on {}: {:?}",
                    workload.name,
                    run.stats
                );
            } else {
                assert_eq!(
                    run.stats.native_property_handoffs, 0,
                    "expected zero string handoffs on {}: {:?}",
                    workload.name, run.stats
                );
            }
            assert!(
                baseline_counters.copied_bytes <= interp_counters.copied_bytes
                    || workload.name == "bounded_loop_concat_op_add_and_concat",
                "baseline copied more bytes than interpreter on {}: base={} interp={}",
                workload.name,
                baseline_counters.copied_bytes,
                interp_counters.copied_bytes
            );
            if workload.name == "zero_copy_substring_and_substr" {
                assert!(
                    baseline_counters.copied_bytes * 5 < interp_counters.copied_bytes,
                    "expected >5x copied-byte reduction on {}: base={} interp={}",
                    workload.name,
                    baseline_counters.copied_bytes,
                    interp_counters.copied_bytes
                );
            } else if workload.name == "bounded_loop_concat_op_add_and_concat" {
                // Once each 48-iteration loop crosses the 256-unit flat threshold
                // (~12 iterations), the remaining ~36 iterations defer to zero-copy
                // ropes instead of O(N^2) flat copying.
                assert!(
                    baseline_counters.concat_deferred_hits > 500,
                    "expected deferred rope concat hits on {}: {:?}",
                    workload.name,
                    baseline_counters
                );
            } else {
                assert_eq!(
                    baseline_counters.copied_bytes, 0,
                    "expected zero copied bytes on native workload {}: {:?}",
                    workload.name, baseline_counters
                );
            }

            let speedup = if baseline_elapsed.as_nanos() > 0 {
                interp_elapsed.as_secs_f64() / baseline_elapsed.as_secs_f64()
            } else {
                0.0
            };
            eprintln!(
                "[baseline-string-perf] {:38} interp={:7.2}ms baseline={:7.2}ms ratio={:5.2}x entries={} osr={} call_ho={} str_ho={}(sl={},cat={}) slow={} hit_rate={:.2} interp_hits={} interp_bytes={} base_bytes={}",
                workload.name,
                interp_elapsed.as_secs_f64() * 1000.0,
                baseline_elapsed.as_secs_f64() * 1000.0,
                speedup,
                run.stats.native_entries,
                run.stats.native_osr_entries,
                run.stats.native_call_handoffs,
                run.stats.native_property_handoffs,
                run.stats.string_slice_handoffs,
                run.stats.string_concat_handoffs,
                run.stats.slow_exits,
                run.stats.string_guarded_hit_rate(),
                interp_counters.total_hits(),
                interp_counters.copied_bytes,
                baseline_counters.copied_bytes,
            );
        }
    }

    #[test]
    fn gc_pressure_fallbacks_and_exact_budgets_preserve_parity() {
        // Interleave object/array/rope allocations with warmed native string ops
        // so GC cycles run across native entries and resumes without dangling handles.
        let gc_source = r##"
            function inspect(s, pre, suf, idx) {
                var score = s.length + s.charCodeAt(idx) + s.codePointAt(idx);
                if (s[idx] === s.charAt(idx)) score = score + 10;
                if (s.startsWith(pre)) score = score + 20;
                if (s.endsWith(suf)) score = score + 40;
                return score;
            }
            var acc = 0;
            for (var i = 0; i < 120; i++) {
                var junk = { a: i, b: [i, i + 1, "tmp-" + i] };
                var rope = "head-" + junk.a + "-";
                for (var r = 0; r < 5; r++) rope = rope + "ab\u03B1\uD83D\uDE00";
                rope = rope + "-tail";
                var flat = "head-\u03B1\uD83D\uDE00-tail";
                acc = acc + inspect(flat, "head-", "-tail", i & 7);
                if (i % 15 === 0) {
                    acc = acc + inspect(rope, "head-", "-tail", 10);
                }
            }
            acc;
        "##;
        let expected_gc = compile_js(gc_source)
            .execute_interpreted_value(3_000_000)
            .unwrap();
        let run_gc = execute_script_with_baseline(&compile_js(gc_source), 3_000_000).unwrap();
        assert_eq!(run_gc.value, expected_gc);
        assert!(run_gc.stats.compiled_blocks >= 1, "{:?}", run_gc.stats);
        assert!(run_gc.stats.native_entries >= 40, "{:?}", run_gc.stats);

        // Combined exact instruction-budget parity sweep across all specialized
        // native string ops (length, indexing, comparison, charCodeAt/charAt/
        // codePointAt, startsWith, endsWith).
        let budget_source = r#"
            function combo(s, other, idx) {
                var n = s.length + s.charCodeAt(idx) + s.codePointAt(idx);
                if (s[idx] === s.charAt(idx)) n = n + 1;
                if (s < other) n = n + 2;
                if (s.startsWith("ab")) n = n + 4;
                if (s.endsWith("ef")) n = n + 8;
                return n;
            }
            var acc = 0;
            for (var k = 0; k < 65; k++) {
                acc = acc + combo("abcdef", "abcdeg", k & 3);
            }
            acc;
        "#;
        let mut low = 0usize;
        let mut high = 300_000usize;
        let expected_b = compile_js(budget_source)
            .execute_interpreted_value(high)
            .unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match compile_js(budget_source).execute_interpreted_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(error) => panic!("{error:?}"),
            }
        }
        for budget in high.saturating_sub(35)..=high {
            let interp = compile_js(budget_source).execute_interpreted_value(budget);
            let jit = execute_script_with_baseline(&compile_js(budget_source), budget);
            match (interp, jit) {
                (
                    Err(interpreter::Error::BudgetExceeded(a)),
                    Err(interpreter::Error::BudgetExceeded(b)),
                ) => assert_eq!(a, b, "budget {budget}"),
                (Ok(a), Ok(run)) => {
                    assert_eq!(run.value, a, "budget {budget}");
                    assert_eq!(a, expected_b, "budget {budget}");
                }
                (e, a) => panic!("budget {budget}: interp={e:?}, baseline={a:?}"),
            }
        }
    }

    const DIFF_CORPUS: &str = r##"
        function emit(tag, val) {
            print(tag + "=" + String(val));
        }

        function idxOp(s, i) {
            var ch = s[i];
            var ca = s.charAt(i);
            var chCode = ch === undefined ? "undef" : ch.charCodeAt(0);
            var caCode = ca === "" ? "empty" : ca.charCodeAt(0);
            return s.length + ":" + chCode + ":" + s.charCodeAt(i) + ":" + caCode + ":" + s.codePointAt(i);
        }
        function cmpOp(a, b) {
            return (a === b) + "," + (a !== b) + "," + (a == b) + "," + (a != b)
                + "," + (a < b) + "," + (a <= b) + "," + (a > b) + "," + (a >= b);
        }
        function affixOp(s, pre, suf, pos, endPos) {
            return s.startsWith(pre, pos) + "," + s.endsWith(suf, endPos);
        }
        function findOp(x, needle, pos) {
            return x.indexOf(needle, pos) + "," + x.includes(needle, pos);
        }
        function sliceOp(s, a, b) {
            return s.substring(a, b) + "|" + s.substr(a, b);
        }

        // Warm all five functions past Baseline promotion.
        var warmAcc = 0;
        for (var w = 0; w < 70; w++) {
            var ch = "abc\u03B1\uD83D\uDE00".charCodeAt(w & 3);
            if (cmpOp("ab", "ac").length > 0) warmAcc = warmAcc + ch;
            if (affixOp("abcdef", "ab", "ef", 0, 6).length > 0) warmAcc = warmAcc + 1;
            if (idxOp("ab\u03B1\uD83D\uDE00", w & 3).length > 0) warmAcc = warmAcc + 1;
            if (findOp("abcdef", "cd", 0).length > 0) warmAcc = warmAcc + 1;
            if (sliceOp("abcdef", 1, 2).length > 0) warmAcc = warmAcc + 1;
        }
        emit("warm", warmAcc);

        // Flat ASCII, BMP, supplementary surrogate pair, lone surrogates, OOB.
        var uni = "A\u03B1\uD83D\uDE00\uD800Z";
        emit("uni0", idxOp(uni, 0));
        emit("uni1", idxOp(uni, 1));
        emit("uni2", idxOp(uni, 2));
        emit("uni3", idxOp(uni, 3));
        emit("uni4", idxOp(uni, 4));
        emit("uniOob", idxOp(uni, 99));
        emit("uniNeg", idxOp(uni, -1));

        // Rope with surrogate pair split across leaf boundary.
        var rLeft = "0123\uD83D";
        var rRight = "\uDE00789";
        var rope = rLeft + rRight;
        for (var r = 0; r < 4; r++) rope = rope + rope;
        emit("ropeLead", idxOp(rope, 4));
        emit("ropeTrail", idxOp(rope, 5));
        emit("ropeMid", idxOp(rope, 74));

        // Equality & relational comparisons across flat, UTF-16, lone surrogates, ropes.
        emit("cmpEq", cmpOp("alpha", "al" + "pha"));
        emit("cmpLt", cmpOp("alpha", "alphb"));
        emit("cmpUni", cmpOp("a\u03B1", "a\u03B2"));
        emit("cmpSur", cmpOp("\uD800", "\uDC00"));
        emit("cmpRope", cmpOp(rope, rope));
        emit("cmpRopeNe", cmpOp(rope, rope + "!"));
        emit("cmpMix", cmpOp("42", 42));

        // startsWith, endsWith, includes (undefined/null/negative/OOB/UTF-16).
        var hay = "alpha-beta-\u03B1\uD83D\uDE00-delta";
        emit("sw0", affixOp(hay, "alpha-", "-delta", 0, undefined));
        emit("swPos", affixOp(hay, "beta-", "\uD83D\uDE00", 6, 14));
        emit("swNull", affixOp(hay, "alpha-", "-delta", null, null));
        emit("swNeg", affixOp(hay, "alpha-", "-delta", -5, -5));
        emit("swOob", affixOp(hay, "", "", 999, 999));
        emit("inc", hay.includes("beta-", 6) + "," + hay.includes("\uD83D\uDE00") + "," + hay.includes("nope"));

        // RegExp TypeError and observable Symbol.match=false ordering.
        var log = "";
        try { affixOp("abc", /a/, "c", 0, 3); } catch (e) { log = log + e.name + ";"; }
        try { affixOp("abc", "a", /c/, 0, 3); } catch (e) { log = log + e.name + ";"; }
        var objNeedle = { toString() { log = log + "N;"; return "bc"; } };
        objNeedle[Symbol.match] = false;
        var objPos = { valueOf() { log = log + "P;"; return 1; } };
        emit("obsSw", affixOp("abcd", objNeedle, "cd", objPos, undefined) + "|" + log);

        // Mid-run prototype mutation + restore + wrapper own method.
        var origStart = String.prototype.startsWith;
        String.prototype.startsWith = function () { return "mutated"; };
        var mut = affixOp("abc", "a", "c", 0, 3);
        String.prototype.startsWith = origStart;
        var w = new String("abc");
        w.endsWith = function () { return "wrap"; };
        emit("mut", mut + "|" + affixOp("abc", "a", "c", 0, 3) + "|" + affixOp(w, "a", "c", 0, 3));

        // Direct indexOf/includes, rope affixes, zero-copy + multi-unit substring/substr,
        // polymorphic Array/TypedArray fallback, and detached call aliases.
        var mixed = "A\u0141-alpha-beta-\u03B1\uD83D\uDE00-gamma";
        emit("findMix", findOp(mixed, "gamma", 0) + "|" + findOp(mixed, "\u0141-", 0) + "|" + findOp(mixed, "nope", 0));
        emit("findPos", findOp(mixed, "-", 3) + "|" + findOp(mixed, "", 999) + "|" + findOp(mixed, "A", null));
        emit("findPoly", findOp([10, 20, 30], 20, 0) + "|" + findOp(new Uint8Array([4, 5, 6]), 5, 0));
        emit("ropeAffix", affixOp(rope, "0123\uD83D\uDE00", "789", 0, undefined) + "|" + affixOp(rope, "\uD83D\uDE00789", "\uD83D\uDE00", 4, 6));
        emit("sliceOps", sliceOp("abcdef", 1, 4) + ";" + sliceOp("abcdef", 4, 1) + ";" + sliceOp("abcdef", -2, 1) + ";" + sliceOp("abcdef", 0, undefined));
        var dIdx = String.prototype.indexOf;
        var dInc = String.prototype.includes;
        var origI = String.prototype.indexOf;
        String.prototype.indexOf = function () { return 777; };
        emit("detached", findOp("abc", "b", 0) + "|" + dIdx.call("abcdef", "de", 1) + "|" + dInc.call("abcdef", "ef", 2));
        String.prototype.indexOf = origI;

        // Multi-unit zero-copy slicing + deferred op_add/concat + multi-leaf split-surrogate rope search + closures.
        function concatOp(a, b, c) { return (a + b).concat(c); }
        var splitRope = ("01\uD83D" + "\uDE00ab") + ("cd\u03B1" + "ef");
        for (var q = 0; q < 2; q++) splitRope = splitRope + splitRope;
        var cw = "";
        for (var m = 0; m < 65; m++) {
            cw = concatOp("a", "b", "c");
            findOp(splitRope, "\uD83D\uDE00ab", 0);
            sliceOp("abcdefghij", 1, 6);
        }
        emit("ropeSearch", findOp(splitRope, "\uD83D\uDE00ab", 0) + "|" + findOp(splitRope, "ab" + "cd", 3) + "|" + splitRope.lastIndexOf("\uD83D\uDE00ab"));
        var sliceNeedle = "xx\uD83D\uDE00abyy".substring(2, 6);
        emit("sliceNeedle", splitRope.indexOf(sliceNeedle, 0) + "|" + splitRope.includes(sliceNeedle, 4) + "|" + (sliceNeedle === "\uD83D\uDE00ab"));
        var loopAcc = "";
        for (var z = 0; z < 25; z++) loopAcc = (loopAcc + "0123456789abcdef").concat("-");
        emit("loopConcat", loopAcc.length + "|" + loopAcc.substring(15, 22) + "|" + cw);
        function makeClos(init) {
            var s = init;
            return function (add) { s = s + add; return s.substring(1, 5); };
        }
        var cl = makeClos("A");
        emit("closure", cl("BCDE") + "|" + cl("FG"));
        var symErr = "";
        try { concatOp("a", Symbol("s"), "b"); } catch (e) { symErr = e.name; }
        var origCat = String.prototype.concat;
        String.prototype.concat = function () { return "mut-cat"; };
        var dCat = origCat;
        emit("catMut", concatOp("a", "b", "c") + "|" + dCat.call("a", "b", "c") + "|" + symErr);
        String.prototype.concat = origCat;
        "done";
    "##;

    fn format_print_line(args: &[interpreter::RuntimeValue]) -> String {
        let mut line = String::new();
        for (index, value) in args.iter().enumerate() {
            if index > 0 {
                line.push(' ');
            }
            let units = match value {
                interpreter::RuntimeValue::String(u) => u.to_vec(),
                interpreter::RuntimeValue::Rope(r) => {
                    r.flatten(r.len()).expect("flatten print rope")
                }
                other => panic!("expected string print argument, got {other:?}"),
            };
            line.push_str(&String::from_utf16_lossy(&units));
        }
        line.push('\n');
        line
    }

    fn run_diff_both() -> (String, String, BaselineStats) {
        let interp_script = compile_js(DIFF_CORPUS);
        let mut interp_out = String::new();
        let interp_val = interp_script
            .execute_interpreted_with_output_result(2_500_000, |args| {
                interp_out.push_str(&format_print_line(args));
                Ok(())
            })
            .expect("interpreter differential corpus");

        let jit_script = compile_js(DIFF_CORPUS);
        let mut jit_out = String::new();
        let mut tier = BaselineTier::new(&jit_script);
        let jit_val = tier
            .execute_value_with_output(2_500_000, |args| {
                jit_out.push_str(&format_print_line(args));
            })
            .expect("baseline differential corpus");
        let stats = tier.stats().clone();

        assert_eq!(jit_val, interp_val);
        assert_eq!(jit_out, interp_out);
        assert!(
            stats.compiled_blocks >= 5,
            "expected idxOp/cmpOp/affixOp/findOp/sliceOp to compile: {stats:?}"
        );
        assert!(
            stats.native_entries >= 50,
            "expected warmed native entries: {stats:?}"
        );
        (interp_out, jit_out, stats)
    }

    #[test]
    fn baseline_string_corpus_matches_interpreter() {
        let (interp_out, jit_out, _stats) = run_diff_both();
        assert_eq!(interp_out, jit_out);
        assert!(interp_out.lines().count() >= 20);
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at the bounded JavaScriptCore wrapper"]
    fn live_native_jsc_differential_string_jit_corpus() {
        let native_jsc = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
        let output = Command::new(&native_jsc)
            .args(["-e", DIFF_CORPUS])
            .output()
            .expect("launch bounded native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "native JSC failed: {output:?}"
        );
        let native_out = String::from_utf8(output.stdout).expect("utf-8 native JSC output");
        let (interp_out, jit_out, stats) = run_diff_both();
        assert_eq!(
            interp_out, native_out,
            "interpreter diverged from native JSC"
        );
        assert_eq!(jit_out, native_out, "baseline diverged from native JSC");
        eprintln!(
            "[live-native-diff] {} lines matched across interpreter, baseline, and native JSC (stats={:?})",
            native_out.lines().count(),
            stats
        );
    }
}
