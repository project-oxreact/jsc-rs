// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

use jsc_rs::baseline::{BaselineStats, BaselineTier};
use jsc_rs::compiler::compile;
use jsc_rs::interpreter::RuntimeValue;
use std::process::Command;

struct DifferentialCase {
    name: &'static str,
    source: &'static str,
    budget: usize,
    expect_osr: bool,
    expect_slow_exit: bool,
    expect_refusal: bool,
}

const FORMAT_PRELUDE: &str = "
function __fmt(v) {
    if (v === null) return 'null';
    let t = typeof v;
    if (t === 'undefined') return 'undefined';
    if (t === 'boolean') return v ? 'bool:true' : 'bool:false';
    if (t === 'string') return 'str:' + v;
    if (t === 'number') {
        if (v !== v) return 'num:NaN';
        if (v === 0 && 1 / v < 0) return 'num:-0';
        return 'num:' + v;
    }
    return t;
}
function __emit(tag, v) {
    print(tag + '=' + __fmt(v));
}
";

const CASES: &[DifferentialCase] = &[
    DifferentialCase {
        name: "hot_integer_loops_and_fib",
        source: "
            function sumRange(n) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    acc += i;
                }
                return acc;
            }
            function countdown(n) {
                var acc = 0;
                while (n > 0) {
                    acc = acc + n;
                    n--;
                }
                return acc;
            }
            function fib(n) {
                var a = 0;
                var b = 1;
                for (var i = 0; i < n; i++) {
                    var next = a + b;
                    a = b;
                    b = next;
                }
                return a;
            }
            __emit('sum_osr', sumRange(700));
            __emit('sum_entry', sumRange(50));
            __emit('countdown', countdown(700));
            var f = 0;
            for (var k = 0; k < 45; k++) {
                f = fib(20);
            }
            __emit('fib20', f);
            f;
        ",
        budget: 1_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "comparisons_branches_and_truthiness",
        source: "
            function classify(a, b) {
                let score = 0;
                if (a < b) score = score + 1;
                if (a <= b) score = score + 2;
                if (a > b) score = score + 4;
                if (a >= b) score = score + 8;
                if (a == b) score = score + 16;
                if (a != b) score = score + 32;
                if (a === b) score = score + 64;
                if (a !== b) score = score + 128;
                let flag = a < b;
                if (flag) {
                    score = score + 256;
                } else {
                    score = score + 512;
                }
                let truthy = a ? 1024 : 2048;
                return score + truthy;
            }
            let total = 0;
            for (var i = -25; i < 25; i++) {
                total = total + classify(i, 0);
            }
            __emit('lt', classify(-5, 3));
            __emit('eq', classify(7, 7));
            __emit('gt', classify(9, -2));
            __emit('zero', classify(0, 0));
            __emit('total', total);
            total;
        ",
        budget: 1_000_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "int32_boundaries_and_osr_overflow",
        source: "
            function add2(a, b) { return a + b; }
            function sub2(a, b) { return a - b; }
            function walkAcrossMax(start, steps) {
                let s = start;
                let i = 0;
                while (i < steps) {
                    s = s + 1;
                    i = i + 1;
                }
                return s;
            }
            for (var w = 0; w < 45; w++) {
                add2(w, 1);
                sub2(w, 1);
            }
            __emit('max_plus_1', add2(2147483647, 1));
            __emit('min_minus_1', sub2(-2147483648, 1));
            __emit('zero_minus_min', sub2(0, -2147483648));
            __emit('max_minus_neg1', sub2(2147483647, -1));
            __emit('min_plus_neg1', add2(-2147483648, -1));
            let crossed = walkAcrossMax(2147483000, 750);
            __emit('osr_crossed', crossed);
            __emit('post_osr_fast', walkAcrossMax(0, 60));
            crossed;
        ",
        budget: 1_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "negative_zero_and_constant_specializations",
        source: "
            function addPair(a, b) { return a + b; }
            function subPair(a, b) { return a - b; }
            function constOps(x) {
                let a = x + 0;
                let b = a + 1;
                let c = b + 127;
                let d = c + 128;
                let e = d - 1;
                let f = e - 128;
                let g = f - 129;
                let h = 100000 - g;
                let k = 100000 + h;
                return k - 100000;
            }
            for (var i = 0; i < 45; i++) {
                addPair(i, 2);
                subPair(i, 2);
                constOps(i);
            }
            __emit('add_nz_nz', addPair(-0, -0));
            __emit('add_nz_pz', addPair(-0, 0));
            __emit('add_pz_nz', addPair(0, -0));
            __emit('sub_nz_pz', subPair(-0, 0));
            __emit('sub_pz_nz', subPair(0, -0));
            __emit('sub_nz_nz', subPair(-0, -0));
            __emit('const_pos', constOps(42));
            __emit('const_neg', constOps(-42));
            __emit('const_nz', constOps(-0));
            subPair(-0, 0);
        ",
        budget: 1_000_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "polymorphic_tag_transitions_and_passthrough",
        source: "
            function polyAdd(a, b) { return a + b; }
            function polySub(a, b) { return a - b; }
            function polyPick(cond, a, b) {
                if (cond) return a;
                return b;
            }
            for (var i = 0; i < 45; i++) {
                polyAdd(i, 3);
                polySub(i, 3);
                polyPick(i, i + 1, i - 1);
            }
            __emit('int_add', polyAdd(10, 20));
            __emit('dbl_add', polyAdd(1.5, 2.25));
            __emit('str_add_r', polyAdd(10, 'px'));
            __emit('str_add_l', polyAdd('v', 9));
            __emit('bool_null', polyAdd(true, null));
            __emit('undef_add', polyAdd(undefined, 1));
            __emit('dbl_sub', polySub(5.5, 2.25));
            __emit('str_sub', polySub('12', '5'));
            __emit('pick_str_t', polyPick(1, 'yes', 'no'));
            __emit('pick_str_f', polyPick(0, 'yes', 'no'));
            __emit('pick_bool_f', polyPick(false, 'yes', 'no'));
            __emit('pick_non_int_cond', polyPick('nonempty', 11, 22));
            __emit('pick_empty_str', polyPick('', 11, 22));
            polyPick(1, 'ok', 'bad');
        ",
        budget: 1_000_000,
        expect_osr: false,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "refused_blocks_closures_and_gc_mixed_stack",
        source: "
            function hotInc(x) { return x + 1; }
            function hotSum2(a, b) { return a + b; }
            function refusedTry(x) {
                // Deletion still requires the interpreter after object creation gained a helper.
                let temporary = { value: x };
                delete temporary.value;
                try { return hotInc(x); } catch (e) { return -1; }
            }
            function makeAdder(seed) {
                let state = seed;
                return function (d) {
                    state = hotSum2(state, d);
                    return state;
                };
            }
            let acc = 0;
            let last = { v: 0 };
            for (var i = 0; i < 60; i++) {
                let fn = makeAdder(i);
                let step = fn(3);
                let cur = { v: refusedTry(step) };
                acc = hotSum2(acc, cur.v);
                last = cur;
            }
            __emit('mixed_acc', acc);
            __emit('mixed_last', last.v);
            acc + last.v;
        ",
        budget: 1_000_000,
        expect_osr: false,
        expect_slow_exit: false,
        // Constant rematerialization now keeps this caller's inline scratch compact enough
        // to compile; the captured closure still hands off scope and the handler block falls
        // back. Output equality above remains the correctness check.
        expect_refusal: false,
    },
    DifferentialCase {
        name: "eval_and_dynamic_function_indexing",
        source: "
            function hotPlus(a, b) { 'use strict'; return a + b; }
            function hotSum(n) {
                'use strict';
                var s = 0;
                for (var i = 0; i < n; i++) {
                    s = s + i;
                }
                return s;
            }
            function directEvalHelper(code, base) {
                return eval(code);
            }
            for (var i = 0; i < 45; i++) {
                hotPlus(i, 2);
            }
            var dyn = new Function('n', 'var s = 0; for (var i = 0; i < n; i++) { s = s + 3; } return s;');
            var dynVal = dyn(650);
            var direct = directEvalHelper('hotPlus(base, hotSum(650))', dynVal);
            var indirect = (0, eval)('(function(x) { var a = 0; for (var j = 0; j < x; j++) a += 1; return a; })(650)');
            __emit('dyn_val', dynVal);
            __emit('direct_eval', direct);
            __emit('indirect_eval', indirect);
            direct + indirect;
        ",
        budget: 1_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "async_suspension_and_proxy_getters",
        source: "
            function hotStep(a, b) { return a + b; }
            for (var i = 0; i < 45; i++) {
                hotStep(i, 1);
            }
            var proxyCalls = 0;
            var box = new Proxy({ a: 10, b: 25 }, {
                get(t, k) {
                    proxyCalls = hotStep(proxyCalls, 1);
                    return hotStep(t[k], proxyCalls);
                }
            });
            async function runAsync(x) {
                var p1 = hotStep(x, box.a);
                var mid = await Promise.resolve(hotStep(p1, 7));
                var p2 = hotStep(mid, box.b);
                return p2;
            }
            runAsync(4).then(function (v) {
                __emit('async_val', v);
                __emit('proxy_calls', proxyCalls);
            });
            hotStep(10, 20);
        ",
        budget: 1_000_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "bitwise_and_shift_hot_loops_and_osr",
        source: "
            function xorshiftLoop(seed, steps) {
                var x = seed | 0;
                for (var i = 0; i < steps; i++) {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x = (x + (i & 255)) | 0;
                }
                return x;
            }
            function bitOps(a, b) {
                var r1 = (a & b) ^ (~a | b);
                var r2 = (a & -1) + (b | 0) + (a ^ 0);
                var r3 = (a & 0x7fff0000) | (b & 0xff);
                var r4 = (a << b) + (a >> b) + (a >>> 1);
                var r5 = (1 << (b & 31)) ^ (-1 >> (b & 7)) ^ (-1 >>> 2);
                var r6 = (a << 0) + (a >> 32) + (a << 33) + (a >> -1);
                return (r1 ^ r2 ^ r3 ^ r4 ^ r5 ^ r6) | 0;
            }
            __emit('xs_osr', xorshiftLoop(246353424, 700));
            __emit('xs_entry', xorshiftLoop(-1234567, 80));
            var acc = 0;
            for (var k = -25; k < 25; k++) {
                acc = (acc ^ bitOps(k * 1000003 | 0, k)) | 0;
            }
            __emit('bit_acc', acc);
            __emit('edge_min', bitOps(-2147483648, 31));
            __emit('edge_max', bitOps(2147483647, -2147483648));
            acc;
        ",
        budget: 1_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "bitwise_and_shift_slow_exits_unsigned_overflow_and_coercions",
        source: "
            function uRight(a, b) { return a >>> b; }
            function bAnd(a, b) { return a & b; }
            function bOr(a, b) { return a | b; }
            function bXor(a, b) { return a ^ b; }
            function bNot(a) { return ~a; }
            function lSh(a, b) { return a << b; }
            function rSh(a, b) { return a >> b; }
            function osrUnsignedCross(start, count) {
                var x = start;
                var acc = 0;
                for (var i = 0; i < count; i++) {
                    acc = (acc + (x >>> 0)) | 0;
                    x = x - 1;
                }
                return x >>> 0;
            }
            for (var i = 0; i < 45; i++) {
                uRight(i + 1, 0);
                bAnd(i, 15);
                bOr(i, 7);
                bXor(i, 3);
                bNot(i);
                lSh(i, 2);
                rSh(i, 1);
            }
            __emit('u_neg1_0', uRight(-1, 0));
            __emit('u_min_0', uRight(-2147483648, 0));
            __emit('u_neg1_1', uRight(-1, 1));
            __emit('u_neg1_32', uRight(-1, 32));
            __emit('u_neg1_neg1', uRight(-1, -1));
            __emit('u_dbl', uRight(3.9, 1));
            __emit('u_undef', uRight(undefined, 0));
            __emit('or_dbl', bOr(3.9, 0));
            __emit('or_neg_dbl', bOr(-3.9, 0));
            __emit('or_nz', bOr(-0, 0));
            __emit('or_nan', bOr(NaN, 0));
            __emit('or_inf', bOr(Infinity, 0));
            __emit('or_big_dbl', bOr(4294967297, 0));
            __emit('and_str', bAnd('12', '5'));
            __emit('xor_null', bXor(null, 5));
            __emit('lsh_bool', lSh(true, 3));
            __emit('rsh_str', rSh('-16', '2'));
            __emit('not_nz', bNot(-0));
            __emit('not_dbl', bNot(1.9));
            __emit('bi_and', bAnd(13n, 6n));
            __emit('bi_not', bNot(5n));
            __emit('bi_lsh', lSh(1n, 4n));
            var errName = 'none';
            try {
                uRight(1n, 1n);
            } catch (e) {
                errName = e.name;
            }
            __emit('bi_ushr_err', errName);
            var crossed = osrUnsignedCross(620, 650);
            __emit('osr_u_cross', crossed);
            crossed;
        ",
        budget: 1_000_000,
        expect_osr: true,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "mul_div_mod_hot_loops_and_osr",
        source: "
            function lcgLoop(seed, steps) {
                var x = seed;
                var acc = 0;
                for (var i = 0; i < steps; i++) {
                    x = (x * 75 + 74) % 65537;
                    var q = (x * 6) / 3;
                    var p2 = x % 16;
                    var p7 = x % 7;
                    acc = (acc + (q % 97) + p2 + p7) % 1000003;
                }
                return acc;
            }
            function exactOps(a, b) {
                var m = (a * 3) * (b * 1);
                var d = (m * 4) / 2;
                var r = (d % 8) + (d % 5);
                return r;
            }
            __emit('lcg_osr', lcgLoop(17, 700));
            __emit('lcg_entry', lcgLoop(123, 60));
            var total = 0;
            for (var k = 1; k <= 50; k++) {
                total = (total + exactOps(k, k + 2)) % 10007;
            }
            __emit('exact_total', total);
            total;
        ",
        budget: 1_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "mul_div_mod_edge_cases_signed_zero_limits_and_slow_exits",
        source: "
            function m(a, b) { return a * b; }
            function d(a, b) { return a / b; }
            function r(a, b) { return a % b; }
            function mConstNeg(x) { return x * -3; }
            function mConstZero(x) { return x * 0; }
            function dConstNeg(x) { return x / -2; }
            function rPow2(x) { return x % 4; }
            function rPow1(x) { return x % 1; }
            function rNeg1(x) { return x % -1; }
            function osrMulOverflow(start, steps) {
                var v = start;
                for (var i = 0; i < steps; i++) {
                    if (i === 620) {
                        v = v * 100000;
                    } else {
                        v = (v + 1) % 1000;
                    }
                }
                return v;
            }
            for (var i = 1; i <= 45; i++) {
                m(i, 3);
                d(i * 2, 2);
                r(i, 5);
                mConstNeg(i);
                mConstZero(i);
                dConstNeg(i * 2);
                rPow2(i);
                rPow1(i);
                rNeg1(i);
            }
            __emit('m_0_neg', m(0, -5));
            __emit('m_neg_0', m(-5, 0));
            __emit('m_0_pos', m(0, 5));
            __emit('m_min_neg1', m(-2147483648, -1));
            __emit('m_ovf', m(65536, 65536));
            __emit('m_cneg_0', mConstNeg(0));
            __emit('m_c0_neg', mConstZero(-7));
            __emit('m_c0_pos', mConstZero(7));
            __emit('m_dbl', m(1.5, 4));
            __emit('m_str', m('6', '7'));
            __emit('m_bi', m(6n, 7n));
            __emit('d_exact', d(-42, 7));
            __emit('d_inexact', d(7, 2));
            __emit('d_0_neg', d(0, -5));
            __emit('d_0_pos', d(0, 5));
            __emit('d_pos_0', d(5, 0));
            __emit('d_neg_0', d(-5, 0));
            __emit('d_0_0', d(0, 0));
            __emit('d_min_neg1', d(-2147483648, -1));
            __emit('d_cneg_0', dConstNeg(0));
            __emit('d_cneg_inexact', dConstNeg(3));
            __emit('d_bi', d(20n, 3n));
            __emit('r_neg_0', r(-4, 2));
            __emit('r_neg_neg_0', r(-4, -2));
            __emit('r_0_neg', r(0, -5));
            __emit('r_neg_rem', r(-5, 2));
            __emit('r_min_neg1', r(-2147483648, -1));
            __emit('r_0', r(5, 0));
            __emit('r_p2_neg0', rPow2(-8));
            __emit('r_p2_neg', rPow2(-9));
            __emit('r_p2_min', rPow2(-2147483648));
            __emit('r_p2_min1', rPow2(-2147483647));
            __emit('r_p1_neg', rPow1(-3));
            __emit('r_p1_pos', rPow1(3));
            __emit('r_n1_neg', rNeg1(-3));
            __emit('r_n1_pos', rNeg1(3));
            __emit('r_dbl', r(5.5, 2));
            var biDivErr = 'none';
            try { d(1n, 0n); } catch (e) { biDivErr = e.name; }
            __emit('bi_div0', biDivErr);
            __emit('osr_mul_ovf', osrMulOverflow(10, 650));
            rPow2(-8);
        ",
        budget: 1_000_000,
        expect_osr: true,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "broadened_comparison_branches_nullish_not_and_switch",
        source: "
            function branchLoop(n) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    var mod = i % 4;
                    var maybe = mod === 0 ? null : (mod === 1 ? undefined : mod);
                    var picked = maybe ?? 10;
                    if (!mod) {
                        acc = acc + picked;
                    } else {
                        switch (mod) {
                            case 1: acc = acc + picked + 1; break;
                            case 2: acc = acc + picked + 2; break;
                            default: acc = acc + picked + 3; break;
                        }
                    }
                    if (maybe == null) {
                        acc = acc + 5;
                    }
                }
                return acc;
            }
            function strictCheck(a, b) { return a === b; }
            function looseNullCheck(a) { return a == null; }
            function notVal(x) { return !x; }
            for (var i = 0; i < 45; i++) {
                strictCheck(i, i);
                looseNullCheck(i);
                notVal(i);
            }
            __emit('branch_osr', branchLoop(650));
            __emit('branch_entry', branchLoop(40));
            __emit('st_null_undef', strictCheck(null, undefined));
            __emit('st_null_null', strictCheck(null, null));
            __emit('st_true_1', strictCheck(true, 1));
            __emit('st_nz_0', strictCheck(-0, 0));
            __emit('st_nan', strictCheck(NaN, NaN));
            __emit('st_str', strictCheck('hi', 'hi'));
            __emit('ln_null', looseNullCheck(null));
            __emit('ln_undef', looseNullCheck(undefined));
            __emit('ln_zero', looseNullCheck(0));
            __emit('ln_str', looseNullCheck(''));
            __emit('not_0', notVal(0));
            __emit('not_null', notVal(null));
            __emit('not_undef', notVal(undefined));
            __emit('not_str', notVal(''));
            __emit('not_nz', notVal(-0));
            branchLoop(40);
        ",
        budget: 1_000_000,
        expect_osr: true,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "mixed_double_comparisons_branches_and_truthiness",
        source: "
            function cmpMask(a, b) {
                var m = 0;
                if (a < b) m += 1;
                if (a <= b) m += 2;
                if (a > b) m += 4;
                if (a >= b) m += 8;
                if (a == b) m += 16;
                if (a != b) m += 32;
                if (a === b) m += 64;
                if (a !== b) m += 128;
                if (!(a < b)) m += 256;
                if (!(a <= b)) m += 512;
                if (!(a > b)) m += 1024;
                if (!(a >= b)) m += 2048;
                return m;
            }
            function truthyMask(x) {
                var r = 0;
                if (x) r += 1;
                if (!x) r += 2;
                if (!!x) r += 4;
                switch (x) {
                    case 0: r += 10; break;
                    case 1.5: r += 20; break;
                    default: r += 40; break;
                }
                return r;
            }
            for (var i = 0; i < 45; i++) {
                cmpMask(i, i + 1);
                truthyMask(i);
            }
            __emit('cmp_nz_pz', cmpMask(-0, 0));
            __emit('cmp_nan_nan', cmpMask(NaN, NaN));
            __emit('cmp_nan_0', cmpMask(NaN, 0));
            __emit('cmp_0_nan', cmpMask(0, NaN));
            __emit('cmp_inf_inf', cmpMask(Infinity, Infinity));
            __emit('cmp_ninf_inf', cmpMask(-Infinity, Infinity));
            __emit('cmp_int_dbl', cmpMask(2147483647, 2147483648));
            __emit('cmp_dbl_int', cmpMask(1.5, 2));
            __emit('cmp_str_num', cmpMask(1.5, '1.5'));
            __emit('cmp_bool_num', cmpMask(1.0, true));
            __emit('cmp_undef_dbl', cmpMask(undefined, 1.5));
            __emit('truth_nz', truthyMask(-0));
            __emit('truth_pz', truthyMask(0));
            __emit('truth_nan', truthyMask(NaN));
            __emit('truth_1_5', truthyMask(1.5));
            __emit('truth_inf', truthyMask(Infinity));
            __emit('truth_ninf', truthyMask(-Infinity));
            __emit('truth_str', truthyMask('ok'));
            cmpMask(-0, 0) + truthyMask(-0);
        ",
        budget: 1_000_000,
        expect_osr: false,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "double_inc_dec_promotion_and_hot_double_osr",
        source: "
            function sumFractional(limit) {
                var acc = 0;
                for (var x = 0.5; x < limit; x++) {
                    acc = acc + x;
                }
                return acc;
            }
            function crossMaxInc(start, end) {
                var total = 0;
                for (var i = start; i < end; i++) {
                    total++;
                }
                return total;
            }
            function crossMinDec(start, end) {
                var total = 0;
                for (var i = start; i > end; i--) {
                    total++;
                }
                return total;
            }
            function stepEdges(x) {
                var a = x;
                var b = a++;
                var c = ++a;
                var d = a--;
                var e = --a;
                return b + c + d + e;
            }
            function countdownTruthy(start) {
                var n = 0;
                var v = start;
                while (v) {
                    n++;
                    v = v - 0.5;
                }
                return n;
            }
            for (var k = 0; k < 45; k++) {
                stepEdges(k);
            }
            __emit('frac_osr', sumFractional(700.5));
            __emit('frac_entry', sumFractional(15.5));
            __emit('cross_max', crossMaxInc(2147483000, 2147483750));
            __emit('cross_min', crossMinDec(-2147483000, -2147483750));
            __emit('countdown_osr', countdownTruthy(350.0));
            __emit('edge_nz', stepEdges(-0));
            __emit('edge_half', stepEdges(0.5));
            __emit('edge_max', stepEdges(2147483647));
            __emit('edge_min', stepEdges(-2147483648));
            __emit('edge_nan', stepEdges(NaN));
            __emit('edge_inf', stepEdges(Infinity));
            __emit('edge_2p53', stepEdges(9007199254740992));
            crossMaxInc(2147483640, 2147483660);
        ",
        budget: 1_500_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "mixed_mode_nested_numeric_hot_functions_and_osr_calls",
        source: "
            function leaf(a, b) {
                return a * 3 + b * 2 - 0.5;
            }
            function mid(x, y) {
                var p = leaf(x + 1, y);
                var q = leaf(y, p - x);
                return p + q;
            }
            function outerLoop(n) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    acc = acc + mid(i, i + 0.5);
                }
                return acc;
            }
            function signedZeroChain(a, b) {
                var r = leaf(a, b);
                return r - r;
            }
            for (var w = 0; w < 45; w++) {
                signedZeroChain(w, 1);
            }
            __emit('nested_osr', outerLoop(620));
            __emit('nested_entry', outerLoop(25));
            __emit('mid_overflow', mid(2147483647, 1));
            __emit('mid_neg0', mid(-0, 0));
            __emit('sz_chain', signedZeroChain(4, 2));
            outerLoop(25);
        ",
        budget: 3_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "mixed_mode_polymorphic_calls_and_getter_side_effects",
        source: "
            function hotCalc(a, b) {
                return a * 7 + b;
            }
            function tryCalc(a, b) {
                try { return a - b; } catch (e) { return -99; }
            }
            function polyDispatch(fn, a, b) {
                var keep = a + 3;
                var out = fn(a, b);
                return out + keep;
            }
            function getterPipeline(getFn, obj, key, bumpFn, seed) {
                var p = bumpFn(seed);
                var v = getFn(obj, key);
                var q = bumpFn(seed + 1);
                return p + v + q;
            }
            var hits = 0;
            var closureCalc = function(a, b) {
                hits = hits + 1;
                return a + b + hits;
            };
            var boundCalc = hotCalc.bind(null, 4);
            var proxyCalc = new Proxy(hotCalc, {
                apply(target, thisArg, argList) {
                    hits = hits + 10;
                    return target(argList[0], argList[1]) + 50;
                }
            });
            var dynamicFn = new Function('a', 'b', 'return a * 2 + b * 3;');
            var holder = {
                get score() {
                    hits = hits + 100;
                    var scratch = { k: hits, arr: [1, 2, 3] };
                    return hotCalc(scratch.k, 5);
                }
            };
            var bump = function(x) { hits = hits + 2; return x + hits; };
            for (var i = 0; i < 60; i++) {
                polyDispatch(hotCalc, i, 2);
                getterPipeline(Reflect.get, { score: i }, 'score', function(x) { return x; }, i);
            }
            __emit('poly_hot', polyDispatch(hotCalc, 5, 6));
            __emit('poly_try', polyDispatch(tryCalc, 19, 4));
            __emit('poly_closure', polyDispatch(closureCalc, 3, 8));
            __emit('poly_math', polyDispatch(Math.max, 11, 27));
            __emit('poly_bound', polyDispatch(boundCalc, 9, 999));
            __emit('poly_proxy', polyDispatch(proxyCalc, 2, 5));
            __emit('poly_dyn', polyDispatch(dynamicFn, 6, 7));
            __emit('getter_pipe', getterPipeline(Reflect.get, holder, 'score', bump, 10));
            var errKind = 'none';
            try {
                polyDispatch(null, 1, 2);
            } catch (e) {
                errKind = e.name;
            }
            __emit('poly_err', errKind);
            __emit('hits', hits);
            hits;
        ",
        budget: 2_500_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "mixed_mode_no_duplicate_execution_ordered_side_effects",
        source: "
            function stepPair(pre, body, post, x) {
                var a = pre(x);
                var b = body(a, x + 2);
                var c = post(b);
                return a + b + c;
            }
            function loopWithCalls(n, tick) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    acc = acc + tick(i);
                }
                return acc;
            }
            var seq = '';
            var ticks = 0;
            var pre = function(x) { seq = seq + 'P' + x + ','; return x + 1; };
            var body = function(a, b) { seq = seq + 'M' + a + ':' + b + ','; return a * 2 + b; };
            var post = function(v) { seq = seq + 'E' + v + ';'; return v + 5; };
            var tick = function(i) { ticks = ticks + 1; return i + 1; };
            for (var w = 0; w < 55; w++) {
                stepPair(function(x) { return x; }, function(a, b) { return a + b; }, function(v) { return v; }, w);
            }
            __emit('ord1', stepPair(pre, body, post, 3));
            __emit('ord2', stepPair(pre, body, post, 7));
            // Slow-exit on string concatenation after continuation must not re-run calls.
            __emit('ord_str', stepPair(pre, function(a, b) { seq = seq + 'S' + a + ','; return 'v' + b; }, post, 9));
            // Throwing inside body must not invoke post or re-invoke pre.
            var threw = 0;
            try {
                stepPair(pre, function(a) { seq = seq + 'T' + a + ','; throw new Error('stop'); }, post, 11);
            } catch (e) {
                threw = 1;
            }
            __emit('loop_sum', loopWithCalls(620, tick));
            __emit('loop_ticks', ticks);
            __emit('threw', threw);
            __emit('seq', seq);
            ticks + threw;
        ",
        budget: 2_500_000,
        expect_osr: true,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "mixed_mode_recursion_mutual_recursion_and_stack_overflow",
        source: "
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            function even(n) {
                if (n === 0) return 1;
                return odd(n - 1);
            }
            function odd(n) {
                if (n === 0) return 0;
                return even(n - 1);
            }
            function mixRec(n) {
                if (n <= 0) return 0.5;
                return mixRec(n - 1) + 1.25;
            }
            function overflowRec(n) {
                return overflowRec(n + 1) + 1;
            }
            var m = 0;
            for (var k = 0; k < 45; k++) {
                m = m + even(16) + odd(17);
            }
            __emit('fib14', fib(14));
            __emit('mutual', m);
            __emit('mix_rec', mixRec(12));
            var ov = 'none';
            try {
                overflowRec(0);
            } catch (e) {
                ov = e.name;
            }
            __emit('overflow', ov);
            __emit('post_ov_fib', fib(10));
            fib(10) + m;
        ",
        budget: 3_000_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "property_own_proto_osr_and_inline_cache_hits",
        source: "
            function sumPropOsr(obj, n) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    var cur = obj.val;
                    obj.val = cur + obj.step;
                    var miss = obj.missing;
                    if (miss === undefined) {
                        acc = acc + cur;
                    } else {
                        acc = acc + cur + miss;
                    }
                }
                return acc;
            }
            function readChain(o) {
                return o.a + o.b;
            }
            var proto1 = { step: 2, b: 100 };
            var proto2 = { step: 3, b: 250, missing: 5 };
            var state = Object.create(proto1);
            state.val = 1;
            state.a = 7;

            var s1 = sumPropOsr(state, 620);
            proto1.missing = 11;
            var s2 = sumPropOsr(state, 12);
            Object.setPrototypeOf(state, proto2);
            var s3 = sumPropOsr(state, 10);

            for (var k = 0; k < 55; k++) {
                readChain(state);
            }
            var c1 = readChain(state);
            Object.setPrototypeOf(state, proto1);
            var c2 = readChain(state);

            __emit('s1', s1);
            __emit('s2', s2);
            __emit('s3', s3);
            __emit('val', state.val);
            __emit('c1', c1);
            __emit('c2', c2);
            s1 + s2 + s3 + c1 + c2;
        ",
        budget: 3_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "property_shape_transitions_polymorphic_megamorphic_and_invalidations",
        source: "
            function getX(o) { return o.x; }
            function setXStrict(o, v) { 'use strict'; o.x = v; return o.x; }
            function setXSloppy(o, v) { o.x = v; return o.x; }
            function getPoly(o) { return o.k; }

            var seed = { x: 1, k: 1 };
            for (var i = 0; i < 60; i++) {
                getX(seed);
                setXStrict(seed, i);
                setXSloppy(seed, i);
                getPoly(seed);
            }

            // StoreNewProperty transition followed by cached own updates.
            var fresh = {};
            var t1 = setXStrict(fresh, 14);
            var t2 = setXStrict(fresh, 29);

            // Read-only attribute transition.
            var ro = { x: 5 };
            setXStrict(ro, 6);
            Object.defineProperty(ro, 'x', { writable: false });
            var roSloppy = setXSloppy(ro, 99);
            var roErr = 'none';
            try { setXStrict(ro, 99); } catch (e) { roErr = e.name; }

            // Data -> accessor transition.
            var acc = { x: 10 };
            var accHits = 0;
            var accBacking = 40;
            getX(acc);
            Object.defineProperty(acc, 'x', {
                get() { accHits = accHits + 1; return accBacking; },
                set(v) { accHits = accHits + 10; accBacking = v * 2; },
                configurable: true
            });
            var a1 = getX(acc);
            var a2 = setXStrict(acc, 21);

            // Delete revealing prototype, and Object.freeze.
            var delProto = { x: 77 };
            var delObj = Object.create(delProto);
            delObj.x = 3;
            var d1 = getX(delObj);
            delete delObj.x;
            var d2 = getX(delObj);

            var frz = { x: 12 };
            setXStrict(frz, 13);
            Object.freeze(frz);
            var frzSloppy = setXSloppy(frz, 88);
            var frzErr = 'none';
            try { setXStrict(frz, 88); } catch (e) { frzErr = e.name; }

            // Non-extensible new-property store.
            var sealed = Object.preventExtensions({});
            var neSloppy = setXSloppy(sealed, 7);
            var neErr = 'none';
            try { setXStrict(sealed, 7); } catch (e) { neErr = e.name; }

            // Polymorphic (4 shapes) -> megamorphic (6 shapes).
            var polys = [
                { k: 1 },
                { p1: 0, k: 2 },
                { p2: 0, k: 3 },
                { p3: 0, k: 4 },
                { p4: 0, k: 5 },
                { p5: 0, k: 6 }
            ];
            var polySum = 0;
            for (var j = 0; j < polys.length; j++) {
                polySum = polySum + getPoly(polys[j]);
            }

            __emit('trans', t1, t2);
            __emit('ro', roSloppy, roErr);
            __emit('acc', a1, a2, accHits);
            __emit('del', d1, d2);
            __emit('frz', frzSloppy, frzErr);
            __emit('ne', neSloppy, neErr);
            __emit('poly', polySum);
            t2 + a2 + d2 + polySum + accHits;
        ",
        budget: 2_500_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "property_getters_setters_throws_proxies_and_gc_churn",
        source: "
            function bump(v) { return v * 3 + 1; }
            function readWrite(o, delta, transform) {
                'use strict';
                var a = o.x;
                var b = transform(a);
                o.x = b + delta;
                return o.x;
            }
            function readKey(o, k) {
                return o[k];
            }

            var plain = { x: 1 };
            for (var i = 0; i < 60; i++) {
                readWrite(plain, 1, bump);
                readKey(plain, 'x');
            }

            var log = '';
            var backing = 4;
            var obs = {
                get x() {
                    log = log + 'G' + backing + ',';
                    var tmp = { k: backing, list: [1, 2, 3, 4] };
                    return tmp.k;
                },
                set x(v) {
                    log = log + 'S' + v + ',';
                    if (v > 50) throw new RangeError('too-big');
                    backing = v;
                }
            };

            var r1 = readWrite(obs, 2, bump);
            var r2 = readWrite(obs, 1, bump);
            var setErr = 'none';
            try {
                readWrite(obs, 10, bump);
            } catch (e) {
                setErr = e.name + ':' + e.message;
            }

            var proxyLog = 0;
            var px = new Proxy({ x: 5 }, {
                get(t, k) { proxyLog = proxyLog + 1; return t[k] + 2; },
                set(t, k, v) { proxyLog = proxyLog + 10; t[k] = v - 1; return true; }
            });
            var pr = readWrite(px, 3, bump);

            var nullErr = 'none';
            try { readWrite(null, 1, bump); } catch (e) { nullErr = e.name; }
            var undefErr = 'none';
            try { readWrite(undefined, 1, bump); } catch (e) { undefErr = e.name; }

            var sw = new String('xyz');
            var arr = [10, 20, 30];
            __emit('obs', r1, r2, backing, setErr, log);
            __emit('proxy', pr, proxyLog);
            __emit('errs', nullErr, undefErr);
            __emit('exotic', readKey(sw, 1), readKey(sw, 'length'), readKey('abcd', 'length'), readKey(arr, 'length'), readKey(arr, 2));
            r1 + r2 + pr + proxyLog;
        ",
        budget: 2_500_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "scope_closures_mixed_property_outer_helpers_and_osr",
        source: "
            function makeEngine(start, cfg) {
                let acc = start;
                const scale = 3;
                function outerHelper(v) {
                    return v * scale + 1;
                }
                function step(x) {
                    acc = acc + outerHelper(x) + cfg.bias;
                    cfg.count = cfg.count + 1;
                    return acc + cfg.count;
                }
                function runOsr(n) {
                    let total = 0;
                    for (let i = 0; i < n; i++) {
                        acc = acc + 1;
                        cfg.count = cfg.count + 1;
                        total = total + acc + cfg.bias;
                    }
                    return total;
                }
                return { step: step, runOsr: runOsr };
            }

            function makeChain(a) {
                let x = a;
                return function mid(b) {
                    let y = b;
                    return function leaf(c) {
                        x = x + 1;
                        y = y + 2;
                        return x + y + c;
                    };
                };
            }

            let cfg1 = { bias: 2, count: 0 };
            let cfg2 = { bias: 5, count: 0 };
            let e1 = makeEngine(10, cfg1);
            let e2 = makeEngine(100, cfg2);
            let s1 = 0;
            let s2 = 0;
            for (let i = 0; i < 60; i++) {
                s1 = e1.step(2);
                s2 = e2.step(3);
            }
            let osr = e1.runOsr(620);

            let leaf1 = makeChain(1)(10);
            let leaf2 = makeChain(30)(100);
            let c1 = 0;
            let c2 = 0;
            for (let i = 0; i < 55; i++) {
                c1 = leaf1(i);
                c2 = leaf2(i);
            }

            __emit('engine', s1, s2, osr, cfg1.count, cfg2.count);
            __emit('chain', c1, c2);
            s1 + s2 + osr + c1 + c2;
        ",
        budget: 3_500_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "scope_tdz_const_aliased_args_reenter_megamorphic_and_eval",
        source: "
            function tdzFlow() {
                function readLater() { return later + 2; }
                let err = 'none';
                try { readLater(); } catch (e) { err = e.name; }
                let later = 40;
                let out = 0;
                for (let i = 0; i < 55; i++) out = readLater();
                return err + ':' + out;
            }

            function constFlow() {
                const limit = 15;
                function check(v) {
                    if (v > 0) return limit + v;
                    limit = 99;
                    return limit;
                }
                let acc = 0;
                for (let i = 1; i <= 55; i++) acc = acc + check(i);
                let err = 'none';
                try { check(0); } catch (e) { err = e.name; }
                return err + ':' + acc;
            }

            function aliasedFlow(a) {
                function addToA(d) {
                    a = a + d;
                    return a;
                }
                let r = 0;
                for (let i = 0; i < 55; i++) r = addToA(2);
                arguments[0] = 300;
                let after = addToA(7);
                return r + ':' + after + ':' + arguments[0];
            }

            function liveReenterFlow() {
                let fns = [];
                let out = [];
                for (let i = 0; i < 4; i++) {
                    function readI() {
                        let s = 0;
                        for (let j = 0; j < 15; j++) s = s + i;
                        return s;
                    }
                    fns.push(readI);
                    if (i === 0) {
                        for (let w = 0; w < 55; w++) readI();
                    }
                    out.push(fns[0]());
                }
                for (let k = 0; k < fns.length; k++) out.push(fns[k]());
                return out.join(',');
            }

            function makeSlot(seed) {
                let n = seed;
                return function bump(d) {
                    n = n + d;
                    return n;
                };
            }
            let slots = [];
            for (let k = 0; k < 6; k++) slots.push(makeSlot(k * 10));
            let mega = 0;
            for (let round = 0; round < 80; round++) {
                mega = mega + slots[round % 6](1);
            }

            var dynVal = 11;
            function readDyn(x) { return dynVal + x; }
            for (let i = 0; i < 55; i++) readDyn(i);
            let before = readDyn(4);
            (0, eval)('var dynVal = 88;');
            let after = readDyn(4);

            __emit('tdz', tdzFlow());
            __emit('const', constFlow());
            __emit('aliased', aliasedFlow(10));
            __emit('reenter', liveReenterFlow());
            __emit('mega', mega);
            __emit('eval', before, after);
            mega + before + after;
        ",
        budget: 3_500_000,
        expect_osr: false,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "array_dense_osr_inc_dec_relational_and_captured_loops",
        source: "
            function fillAndMutate(arr, n) {
                for (let i = 0; i < n; i++) {
                    arr[i] = i * 2 + 1;
                }
                let sum = 0;
                for (let j = arr.length - 1; j >= 0; j--) {
                    let v = arr[j];
                    arr[j] = v + 3;
                    sum += arr[j];
                }
                return sum;
            }

            function twoLoopOsr(arr) {
                let a = 0;
                for (let i = 0; i < 12; i++) {
                    a += arr[i];
                }
                let b = 0;
                for (let j = 0; j < arr.length; j++) {
                    b += arr[j];
                    arr[j] = arr[j] + 1;
                }
                return a + b;
            }

            function incDecEdges(x) {
                let up = x;
                let down = x;
                up++;
                down--;
                return up > down ? up - down : -1;
            }

            function capturedArrays(arr) {
                let fns = [];
                for (let i = 0; i < arr.length; i++) {
                    let k = i;
                    fns[i] = function (m) {
                        return arr[k] * m + k;
                    };
                }
                let acc = 0;
                for (let j = 0; j < fns.length; j++) {
                    acc += fns[j](3);
                }
                return acc;
            }

            let dense = [];
            let r1 = fillAndMutate(dense, 70);
            let r2 = fillAndMutate(dense, 70);

            let big = [];
            for (let k = 0; k < 560; k++) {
                big[k] = (k % 19) - 7;
            }
            let r3 = twoLoopOsr(big);
            let r4 = twoLoopOsr(big);

            let edgeSum = 0;
            for (let i = 0; i < 55; i++) {
                edgeSum += incDecEdges(i);
            }
            let eMax = incDecEdges(2147483647);
            let eMin = incDecEdges(-2147483648);
            let eNeg0 = incDecEdges(-0.0);
            let eFrac = incDecEdges(1.5);

            let small = [2, 5, 8, 11, 14, 17];
            let capSum = 0;
            for (let r = 0; r < 35; r++) {
                capSum += capturedArrays(small);
            }

            __emit('array_dense', r1, r2, r3, r4, dense.length, big[559]);
            __emit('inc_dec', edgeSum, eMax, eMin, eNeg0, eFrac);
            __emit('captured_arr', capSum);
            r1 + r2 + r3 + r4 + edgeSum + capSum;
        ",
        budget: 4_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "array_holes_prototypes_invalidations_accessors_freeze_and_gc",
        source: "
            'use strict';
            let hooks = 0;

            function readArr(arr, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    let v = arr[i];
                    if (v !== undefined) s += v;
                }
                return s;
            }

            function writeArr(arr, n, bias) {
                for (let i = 0; i < n; i++) {
                    arr[i] = i + bias;
                }
                return arr.length;
            }

            let dense = [1, 2, 3, 4, 5, 6, 7, 8];
            let sum = 0;
            for (let r = 0; r < 55; r++) {
                sum += readArr(dense, 8);
                writeArr(dense, 8, r);
            }

            let holey = [10, , 30, , 50];
            let cleanHole = readArr(holey, 5);

            Object.defineProperty(Array.prototype, 1, {
                configurable: true,
                get() { hooks += 7; return 700; },
                set(v) { hooks += v; }
            });
            let protoHole = readArr(holey, 5);
            let dst = [1];
            writeArr(dst, 3, 10);
            delete Array.prototype[1];

            Object.defineProperty(Object.prototype, 2, {
                configurable: true,
                get() { hooks += 11; return 1100; },
                set(v) { hooks += v * 2; }
            });
            let dst2 = [1, 2];
            writeArr(dst2, 4, 5);
            delete Object.prototype[2];

            let accArr = [1, 2, 3];
            let cell = 9;
            Object.defineProperty(accArr, 1, {
                configurable: true,
                enumerable: true,
                get() { hooks += 3; return cell; },
                set(v) { cell = v + 50; }
            });
            let accRead = readArr(accArr, 3);
            writeArr(accArr, 3, 4);

            let throws = 0;
            try { writeArr(Object.freeze([1, 2]), 2, 1); } catch (e) { throws += 1; }
            try { writeArr(Object.preventExtensions([1]), 2, 1); } catch (e) { throws += 2; }
            let fixed = [1, 2];
            Object.defineProperty(fixed, 'length', { writable: false });
            try { writeArr(fixed, 3, 1); } catch (e) { throws += 4; }

            let proxyReads = 0;
            let p = new Proxy([4, 5, 6], {
                get(t, k, r) {
                    if (k === '0' || k === '1' || k === '2') proxyReads++;
                    return Reflect.get(t, k, r);
                }
            });
            let pSum = readArr(p, 3);

            let ta = new Int32Array([10, 20, 30]);
            let taRead = readArr(ta, 3);
            writeArr(ta, 3, 6);

            let objs = [];
            for (let i = 0; i < 60; i++) objs[i] = { v: i * 2 };
            let gcSum = 0;
            for (let i = 0; i < objs.length; i++) gcSum += objs[i].v;

            __emit('array_inv', sum, cleanHole, protoHole, accRead, cell, hooks, throws, proxyReads, pSum, taRead, ta[2], gcSum);
            sum + cleanHole + protoHole + accRead + cell + hooks + throws * 100 + pSum + taRead + ta[2] + gcSum;
        ",
        budget: 4_000_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "transition_slow_exit_reentry_and_try_catch_finally_abrupt",
        source: "
            'use strict';
            let finCount = 0;
            let valOfCount = 0;
            let getCount = 0;
            let setCount = 0;

            function slowResumeLoop(x, n) {
                let head = x + 4;
                let acc = 0;
                for (let i = 0; i < n; i++) acc += i;
                return typeof head === 'string' ? head + ':' + acc : head + acc;
            }

            function maybeBoom(x) {
                if (x < 0) throw x * -10;
                return x + 3;
            }

            function guardedWork(obj, arr, x) {
                let res = 0;
                try {
                    let a = maybeBoom(x);
                    let b = obj.val;
                    arr[0] = a + b;
                    if (x === 9) throw 999;
                    res = a + b + arr[0];
                } catch (e) {
                    res = typeof e === 'number' ? e : 800;
                } finally {
                    finCount++;
                }
                return res;
            }

            function osrInsideTry(n) {
                let s = 0;
                try {
                    for (let i = 0; i < n; i++) s += i;
                    return s;
                } finally {
                    finCount += 4;
                }
            }

            let warm = 0;
            let plain = { val: 5 };
            let buf = [0];
            for (let i = 0; i < 60; i++) {
                warm += slowResumeLoop(i, 4);
                warm += guardedWork(plain, buf, i % 5);
            }

            let box = {
                valueOf() {
                    valOfCount++;
                    return 25;
                }
            };
            let s1 = slowResumeLoop(box, 12);
            let s2 = slowResumeLoop('ok', 8);

            let tDirect = guardedWork(plain, buf, 9);
            let tCallee = guardedWork(plain, buf, -4);
            let throwGetter = {
                get val() {
                    getCount++;
                    throw 77;
                }
            };
            let tGetter = guardedWork(throwGetter, buf, 1);
            let tFrozen = guardedWork(plain, Object.freeze([1]), 1);

            function writeProp(o, v) {
                let out = 0;
                try {
                    o.p = v;
                    out = v;
                } catch (e) {
                    out = e;
                } finally {
                    finCount += 2;
                }
                return out;
            }
            let normal = { p: 0 };
            for (let i = 0; i < 60; i++) warm += writeProp(normal, i);
            let tSetter = writeProp({
                set p(v) {
                    setCount++;
                    throw v + 5;
                }
            }, 12);

            let osrVal = osrInsideTry(610);
            __emit('transitions', warm, s1, s2, valOfCount, tDirect, tCallee, tGetter, tFrozen, tSetter, osrVal, finCount, getCount, setCount);
            warm + s1 + tDirect + tCallee + tGetter + tFrozen + tSetter + osrVal + finCount;
        ",
        budget: 4_000_000,
        expect_osr: true,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "transition_sustained_slow_exit_jettison_recompilation_and_retirement",
        source: "
            function polyAdd(a, b) {
                let r = a + b;
                return r;
            }
            function drive(x, n) {
                let sum = 0;
                for (let i = 0; i < n; i++) {
                    let v = polyAdd(x, i);
                    sum = typeof v === 'string' ? sum + v.length : sum + v;
                }
                return sum;
            }
            let acc = 0;
            for (let i = 0; i < 60; i++) {
                acc += drive(i, 4);
            }
            let strSum = drive('ab', 150);
            let postSum = drive(7, 25);
            __emit('jettison', acc, strSum, postSum);
            acc + strSum + postSum;
        ",
        budget: 3_500_000,
        expect_osr: false,
        expect_slow_exit: true,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "call_ic_monomorphic_direct_method_closure_args_slow_exit_and_gc",
        source: "
            'use strict';
            let side = 0;
            let fin = 0;
            let getHits = 0;
            function directCallee(a, b) {
                side++;
                let y = b === undefined ? 11 : b;
                let res = a + y;
                return b === 5 ? res.length : res;
            }
            function methodCallee(x, y) {
                side++;
                return this.base + x + (y === undefined ? 3 : y);
            }
            function makeClosure(seed) {
                let acc = seed;
                return function step(d) {
                    acc += d;
                    return acc;
                };
            }
            function* excludedGen(x) {
                yield x + 10;
            }
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            function monoDriver(obj, fn, x, mode) {
                let out = 0;
                let a = directCallee(x);
                let b = directCallee(x, 2, 99);
                let m = obj.run(x);
                let c = fn(x);
                try {
                    if (mode === 1) {
                        out = directCallee('str', 5);
                    } else if (mode === 2) {
                        throw 41;
                    } else {
                        out = a + b + m + c;
                    }
                } catch (e) {
                    out = e + a;
                } finally {
                    fin++;
                }
                return out;
            }
            let recv = { base: 17, run: methodCallee };
            let c1 = makeClosure(10);
            let c2 = makeClosure(200);
            let sum = 0;
            for (let i = 0; i < 90; i++) {
                let ephemeral = makeClosure(i % 7);
                sum += monoDriver(recv, (i % 2 === 0) ? c1 : c2, i % 6, 0);
                sum += ephemeral(1);
            }
            let slowRes = monoDriver(recv, c1, 4, 1);
            let catchRes = monoDriver(recv, c2, 3, 2);
            let getterObj = {
                get base() { getHits++; return 29; },
                run: methodCallee
            };
            let getterRes = monoDriver(getterObj, c1, 2, 0);
            let genVal = excludedGen(5).next().value;
            let fibVal = fib(11);
            __emit('mono_ic', sum, slowRes, catchRes, getterRes, genVal, fibVal, side, fin, getHits);
            sum + slowRes + catchRes + getterRes + genVal + fibVal;
        ",
        budget: 4_500_000,
        expect_osr: false,
        // Primitive-string `+` now defers to a `ConcatAdd` handoff and resumes
        // natively instead of slow-exiting to the interpreter.
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "call_ic_polymorphic_megamorphic_excluded_invalidation_and_gc",
        source: "
            'use strict';
            let calls = 0;
            function f1(x, y) { calls++; return x + (y === undefined ? 1 : y); }
            function f2(x) { calls++; return x * 2 + 2; }
            function f3(x, y) { calls++; return this.bias + x + y; }
            function makeF4(k) {
                let captured = k * 3;
                return function f4(x) { calls++; return captured + x; };
            }
            function f5(x) { calls++; return x + 50; }
            function f6(x) { calls++; return x + 60; }
            function* excludedGen(x) { yield x + 100; }

            function poly4(obj, x) { return obj.invoke(x, 2); }
            function polyDispatch(fn, x) { return fn(x); }
            function megaDispatch(fn, x) { return fn(x); }
            function guardedSite(fn, x) {
                let res = 0;
                try {
                    let v = fn(x);
                    res = (v >= 0 || v < 0) ? v : 7;
                } catch (e) {
                    res = 900;
                } finally {
                    res += 1;
                }
                return res;
            }

            let f4a = makeF4(4);
            let objs = [
                { bias: 10, invoke: f1 },
                { bias: 20, invoke: f2 },
                { bias: 30, invoke: f3 },
                { bias: 40, invoke: f4a }
            ];
            let fns3 = [f1, f2, f4a];
            let fns5 = [f1, f2, f4a, f5, f6];

            let total = 0;
            for (let i = 0; i < 140; i++) {
                let ephemeral = makeF4(i % 5);
                total += poly4(objs[i % 4], i % 7);
                total += polyDispatch(fns3[i % 3], i % 9);
                total += polyDispatch(ephemeral, i % 5);
                total += megaDispatch(fns5[i % 5], i % 6);
                total += guardedSite((i % 2 === 0) ? f2 : f5, i % 8);
            }
            let proxyCalls = 0;
            let proxyFn = new Proxy(f2, {
                apply(target, thisArg, argList) {
                    proxyCalls++;
                    return target.apply(thisArg, argList);
                }
            });
            let boundFn = f2.bind(null, 10);
            total += guardedSite(excludedGen, 5);
            total += guardedSite(proxyFn, 6);
            total += guardedSite(boundFn, 7);
            total += guardedSite(123, 8);
            for (let i = 0; i < 16; i++) {
                total += guardedSite((i % 2 === 0) ? f2 : f5, i);
            }
            __emit('poly_ic', total, calls, proxyCalls);
            total + calls + proxyCalls;
        ",
        budget: 5_000_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "construct_ic_new_target_prototype_watch_returns_and_osr",
        source: "
            'use strict';
            let constructed = 0;
            let protoGetters = 0;
            let proxyConstructs = 0;
            let finHits = 0;

            function Point(x, y, mode) {
                constructed++;
                this.x = x;
                this.y = y;
                this.nt = new.target;
                if (mode === 1) return { x: x * 10, y: y * 10, custom: 1 };
                if (mode === 2) return 42;
                if (mode === 3) return 'ignored';
                if (mode === 4) return null;
                if (mode === 5) throw 73;
            }
            Point.prototype.tag = 100;

            function Vec(x, y) { constructed++; this.x = x + 1; this.y = y + 2; }
            Vec.prototype.tag = 200;
            function Pair(x, y) { constructed++; this.x = x * 2; this.y = y * 3; }
            Pair.prototype.tag = 300;
            function Box(x, y) { constructed++; this.x = x + 5; this.y = y + 6; }
            Box.prototype.tag = 400;
            function OsrBox(x, n) {
                constructed++;
                let acc = x;
                for (let i = 0; i < n; i++) acc += i;
                this.x = acc;
            }
            OsrBox.prototype.tag = 450;
            function SubTarget() {}
            SubTarget.prototype.tag = 555;

            function monoMake(C, x, y, mode) {
                let out = 0;
                try {
                    let obj = new C(x, y, mode);
                    out = mode === 1 ? (obj.x + obj.y + obj.custom) : (obj.x + obj.y + (obj.tag | 0));
                } catch (e) {
                    out = typeof e === 'number' ? e : 999;
                } finally {
                    finHits++;
                }
                return out;
            }
            function polyMake(C, x, y) {
                let obj = new C(x, y, 0);
                return obj.x + obj.y + obj.tag;
            }
            function reflectMake(C, x, y, NT) {
                let obj = Reflect.construct(C, [x, y, 0], NT);
                return obj.x + obj.y + obj.tag + (obj.nt === NT ? 1 : 0);
            }

            let ctors = [Point, Vec, Pair, Box];
            let total = 0;
            for (let i = 0; i < 120; i++) {
                total += monoMake(Point, i % 7, i % 5, 0);
                total += polyMake(ctors[i % 4], i % 6, i % 4);
            }
            let osrInst = new OsrBox(3, 620);
            total += osrInst.x + osrInst.tag;

            let rObj = monoMake(Point, 4, 5, 1);
            let rNum = monoMake(Point, 4, 5, 2);
            let rStr = monoMake(Point, 4, 5, 3);
            let rNull = monoMake(Point, 4, 5, 4);
            let rThrow = monoMake(Point, 4, 5, 5);

            let rReflect = reflectMake(Point, 3, 2, SubTarget) + reflectMake(Point, 4, 5, SubTarget);
            class SubPoint extends Point { constructor(x, y) { super(x, y, 0); } }
            SubPoint.prototype.tag = 777;
            let subInst = new SubPoint(3, 4);
            let rSub = subInst.x + subInst.y + subInst.tag + (subInst.nt === SubPoint ? 1 : 0);

            let protoV2 = { tag: 888 };
            Point.prototype = protoV2;
            let rProtoV2 = 0;
            for (let i = 0; i < 10; i++) rProtoV2 += monoMake(Point, i, 1, 0);

            Point.prototype = 123;
            let rProtoPrim = 0;
            for (let i = 0; i < 8; i++) {
                let inst = new Point(i, 2, 0);
                rProtoPrim += inst.x + (Object.getPrototypeOf(inst) === Object.prototype ? 10 : 0);
                total += monoMake(Point, i, 3, 0);
            }

            let getterNT = Point.bind();
            Object.defineProperty(getterNT, 'prototype', {
                configurable: true,
                get() { protoGetters++; return protoV2; }
            });
            let rGetterNT = reflectMake(Point, 4, 5, getterNT);
            let proxyProtoCtor = new Proxy(Vec, {
                get(t, k, r) {
                    if (k === 'prototype') { protoGetters++; return protoV2; }
                    return Reflect.get(t, k, r);
                }
            });
            let rProxyProto = monoMake(proxyProtoCtor, 4, 5, 0);
            let proxyCtor = new Proxy(Vec, {
                construct(t, args, nt) { proxyConstructs++; return Reflect.construct(t, args, nt); }
            });
            let rProxy = monoMake(proxyCtor, 6, 7, 0);
            let rArrow = monoMake((x) => x + 1, 6, 7, 0);

            __emit('ctor_ic', total, rObj, rNum, rStr, rNull, rThrow, rReflect, rSub, rProtoV2, rProtoPrim, rGetterNT, rProxyProto, rProxy, rArrow, constructed, protoGetters, proxyConstructs, finHits);
            total + rObj + rReflect + rSub + rProtoV2 + rProtoPrim + rGetterNT + rProxyProto + rProxy + rArrow;
        ",
        budget: 8_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "varargs_spread_apply_construct_no_replay_and_osr",
        source: "
            'use strict';
            let evalLog = 0;
            let iterOpens = 0;
            let iterSteps = 0;
            let elemGetters = 0;
            let finHits = 0;

            function sumArgs(a, b, c, ...rest) {
                let s = (a | 0) + (b | 0) + (c | 0);
                for (let i = 0; i < rest.length; i++) s += rest[i];
                return s;
            }
            function methodSum(a, b, c) {
                return this.base + (a | 0) + (b | 0) + (c | 0);
            }
            function SpreadPoint(x, y, z) {
                this.total = (x | 0) + (y | 0) + (z | 0);
                if (x === -1) return { total: 999, tag: 0 };
                if (x === -2) throw 61;
            }
            SpreadPoint.prototype.tag = 50;

            function head(x) { evalLog++; return x + 1; }
            function tail(x) { evalLog += 10; return x + 2; }
            function spreadCall(fn, x, arr) {
                let out = 0;
                try {
                    out = fn(head(x), ...arr, tail(x));
                } catch (e) {
                    out = typeof e === 'number' ? e : 888;
                } finally {
                    finHits++;
                }
                return out;
            }
            function spreadMethod(obj, arr) { return obj.m(...arr); }
            function applyCall(fn, recv, list) { return fn.apply(recv, list); }
            function spreadConstruct(C, arr) {
                let out = 0;
                try {
                    let o = new C(...arr);
                    out = o.total + o.tag;
                } catch (e) {
                    out = typeof e === 'number' ? e : 777;
                } finally {
                    finHits++;
                }
                return out;
            }
            function osrSpreadLoop(fn, arr, n) {
                let s = 0;
                for (let i = 0; i < n; i++) s += fn(...arr);
                return s;
            }

            let holder = { base: 100, m: methodSum };
            let dense = [2, 3, 4];
            let total = 0;
            for (let i = 0; i < 70; i++) {
                let ephem = [i % 5, (i + 1) % 5, (i + 2) % 5];
                total += spreadCall(sumArgs, i % 4, ephem);
                total += spreadMethod(holder, dense);
                total += applyCall(methodSum, holder, dense);
                total += spreadConstruct(SpreadPoint, ephem);
            }
            total += osrSpreadLoop(sumArgs, [1, 2, 3], 540);

            let rNullApply = applyCall(sumArgs, null, null) + applyCall(sumArgs, undefined, undefined);
            let rHoley = applyCall(sumArgs, null, [10, , 30]);
            let rArrayLike = applyCall(sumArgs, null, { length: 3, 0: 5, 1: 6, 2: 7 });
            let getterArr = [1, 2];
            Object.defineProperty(getterArr, 1, {
                configurable: true,
                get() { elemGetters++; return 25; }
            });
            let rGetterApply = applyCall(sumArgs, null, getterArr);

            let customIter = {
                [Symbol.iterator]() {
                    iterOpens++;
                    let k = 0;
                    return {
                        next() {
                            iterSteps++;
                            if (k < 2) { k++; return { value: k * 10, done: false }; }
                            return { value: undefined, done: true };
                        }
                    };
                }
            };
            let rCustomHit = spreadCall(sumArgs, 3, customIter);
            let proxyFn = new Proxy(sumArgs, {
                apply(t, thisArg, args) { return t.apply(thisArg, args) + 5; }
            });
            let rCustomProxy = spreadCall(proxyFn, 3, customIter);
            let rCustomThrow = spreadCall(123, 3, customIter);

            let rCtorObj = spreadConstruct(SpreadPoint, [-1, 2, 3]);
            let rCtorThrow = spreadConstruct(SpreadPoint, [-2, 2, 3]);
            SpreadPoint.prototype = { tag: 500 };
            let rCtorProto = spreadConstruct(SpreadPoint, [4, 5, 6]) + spreadConstruct(SpreadPoint, [1, 2, 3]);

            __emit('varargs_ic', total, rNullApply, rHoley, rArrayLike, rGetterApply, rCustomHit, rCustomProxy, rCustomThrow, rCtorObj, rCtorThrow, rCtorProto, evalLog, iterOpens, iterSteps, elemGetters, finHits);
            total + rHoley + rArrayLike + rGetterApply + rCustomHit + rCustomProxy + rCustomThrow + rCtorObj + rCtorThrow + rCtorProto;
        ",
        budget: 12_000_000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refusal: false,
    },
    DifferentialCase {
        name: "bound_call_and_construct_chains_varargs_proxy_and_limits",
        source: "
            'use strict';
            let proxyApplies = 0;
            let finHits = 0;

            function compute(a, b, c, d) {
                return this.bias + a * 1000 + b * 100 + c * 10 + d;
            }
            function BoundPoint(a, b, c) {
                this.sum = a * 100 + b * 10 + c;
                this.nt = new.target;
                if (c === -1) return { sum: 777, tag: 0 };
                if (c === -2) throw 53;
            }
            BoundPoint.prototype.tag = 40;
            function recOverflow(n) { return recBound(n + 1) + 1; }
            let recBound = recOverflow.bind(null);

            function callBound(fn, x, y) {
                let out = 0;
                try { out = fn(x, y); } catch (e) { out = typeof e === 'number' ? e : 900; } finally { finHits++; }
                return out;
            }
            function callBoundSpread(fn, arr) { return fn(...arr); }
            function newBound(C, x) {
                let out = 0;
                try { let o = new C(x); out = o.sum + o.tag; } catch (e) { out = typeof e === 'number' ? e : 950; } finally { finHits++; }
                return out;
            }
            function newBoundSpread(C, arr) { let o = new C(...arr); return o.sum + o.tag; }

            let rA = { bias: 7 };
            let rB = { bias: 999 };
            let bSingle = compute.bind(rA, 1, 2);
            let bChain = compute.bind(rA, 1).bind(rB, 2);
            let cSingle = BoundPoint.bind({ ignored: 1 }, 3, 4);
            let cChain = BoundPoint.bind({ ignored: 1 }, 3).bind({ ignored: 2 }, 4);

            let total = 0;
            for (let i = 0; i < 70; i++) {
                let ephem = compute.bind({ bias: i % 5 }, 1, 2);
                total += callBound(bSingle, i % 6, 3);
                total += callBound(bChain, i % 6, 4);
                total += callBound(ephem, 2, 5);
                total += callBoundSpread(bChain, [i % 5, 6]);
                total += newBound(cSingle, i % 5);
                total += newBound(cChain, i % 5);
                total += newBoundSpread(cChain, [i % 5]);
            }

            function CustomNT() {}
            CustomNT.prototype.tag = 600;
            let rcInst = Reflect.construct(cChain, [5], CustomNT);
            let rReflectBound = rcInst.sum + rcInst.tag + (rcInst.nt === CustomNT ? 1 : 0);

            let rCtorObj = newBound(cChain, -1);
            let rCtorThrow = newBound(cChain, -2);
            BoundPoint.prototype = { tag: 800 };
            let rProtoMut = newBound(cChain, 2) + newBound(cChain, 3);

            let pFn = new Proxy(compute, {
                apply(t, thisArg, args) { proxyApplies++; return t.apply(thisArg, args) + 1; }
            });
            let rExcluded = callBound(pFn.bind(rA, 1, 2), 4, 5)
                + callBound(Math.max.bind(null, 50), 10, 70)
                + newBound(((a, b) => a + b).bind(null, 3), 4);

            let rOv = 'none';
            try { recBound(0); } catch (e) { rOv = e.name; }

            __emit('bound_ic', total, rReflectBound, rCtorObj, rCtorThrow, rProtoMut, rExcluded, rOv, proxyApplies, finHits);
            total + rReflectBound + rCtorObj + rCtorThrow + rProtoMut + rExcluded;
        ",
        budget: 12_000_000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refusal: false,
    },
];

fn full_source(case: &DifferentialCase) -> String {
    format!("{FORMAT_PRELUDE}\n{}", case.source)
}

fn format_print_line(args: &[RuntimeValue]) -> String {
    let mut line = String::new();
    for (index, value) in args.iter().enumerate() {
        if index > 0 {
            line.push(' ');
        }
        let units = value
            .as_utf16()
            .expect("__emit always prints a single string argument");
        line.push_str(&String::from_utf16_lossy(units));
    }
    line.push('\n');
    line
}

fn assert_values_bit_identical(case_name: &str, expected: &RuntimeValue, actual: &RuntimeValue) {
    assert_eq!(actual, expected, "value mismatch in case {case_name}");
    if let (Some(es), Some(as_)) = (expected.as_scalar(), actual.as_scalar()) {
        assert_eq!(
            as_.raw(),
            es.raw(),
            "scalar raw bits mismatch (e.g. -0.0 sign bit) in case {case_name}"
        );
    }
}

fn run_interpreter_and_baseline(case: &DifferentialCase) -> (String, String, BaselineStats) {
    let source = full_source(case);
    let utf16: Vec<u16> = source.encode_utf16().collect();

    let interp_script = compile(&utf16).expect("compile script for interpreter");
    let mut interp_out = String::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(case.budget, |args| {
            interp_out.push_str(&format_print_line(args));
            Ok(())
        })
        .expect("interpreter execution");

    let jit_script = compile(&utf16).expect("compile script for baseline");
    let mut jit_out = String::new();
    let mut tier = BaselineTier::new(&jit_script);
    let jit_value = tier
        .execute_value_with_output(case.budget, |args| {
            jit_out.push_str(&format_print_line(args));
        })
        .expect("baseline tier execution");
    let stats = tier.stats().clone();

    assert_values_bit_identical(case.name, &expected, &jit_value);
    assert_eq!(
        jit_out, interp_out,
        "printed output mismatch in case {}",
        case.name
    );

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        let refusals: Vec<_> = (0..jit_script.function_count())
            .filter_map(|i| tier.refusal(Some(i)).map(|e| (Some(i), e)))
            .chain(tier.refusal(None).map(|e| (None, e)))
            .collect();
        assert!(
            stats.compiled_blocks >= 1,
            "expected native compilation in case {}: {:?}, refusals={:?}",
            case.name,
            stats,
            refusals
        );
        if case.expect_osr {
            assert!(
                stats.native_osr_entries >= 1,
                "expected OSR entry in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
        }
        if case.expect_slow_exit {
            assert!(
                stats.slow_exits >= 1,
                "expected slow exit fallback in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
        }
        if case.expect_refusal {
            assert!(
                stats.refused_blocks >= 1,
                "expected block refusal in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
        }
        if case.name.starts_with("mixed_mode_") {
            assert!(
                (stats.native_call_handoffs >= 10 && stats.native_call_resumes >= 10)
                    || stats.inlined_call_hits >= 10,
                "expected native call handoffs/resumes or inlined calls in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
        }
        if case.name.starts_with("property_") {
            assert!(
                stats.native_property_handoffs >= 20 && stats.native_property_resumes >= 20,
                "expected native property handoffs and resumes in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
            assert!(
                stats.property_cache_hits >= 20,
                "expected property cache hits in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
        }
        if case.name == "property_shape_transitions_polymorphic_megamorphic_and_invalidations" {
            assert!(
                stats.property_cache_invalidations >= 1 && stats.property_cache_misses >= 5,
                "expected property cache invalidations and misses in case {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name.starts_with("scope_") {
            assert!(
                stats.native_scope_handoffs >= 100 && stats.native_scope_resumes >= 100,
                "expected native scope handoffs and resumes in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
            assert!(
                stats.scope_cache_hits >= 100,
                "expected guarded scope cache hits in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
        }
        if case.name == "scope_closures_mixed_property_outer_helpers_and_osr" {
            assert!(
                stats.native_call_handoffs >= 20
                    && stats.native_call_resumes >= 20
                    && stats.property_cache_hits >= 50,
                "expected outer helper calls and property IC hits inside closures in {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name == "scope_tdz_const_aliased_args_reenter_megamorphic_and_eval" {
            assert!(
                stats.scope_cache_invalidations >= 2 && stats.scope_cache_misses >= 10,
                "expected megamorphic + reenter invalidations and misses in {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name.starts_with("array_") {
            assert!(
                stats.array_index_hits
                    + stats.array_native.gets
                    + stats.array_native.lengths
                    + stats.array_native.stores
                    + stats.array_native.appends
                    + stats.array_native.shrinks
                    >= 100,
                "expected guarded array element hits in case {}: {:?}, refusals={:?}",
                case.name,
                stats,
                refusals
            );
        }
        if case.name == "array_holes_prototypes_invalidations_accessors_freeze_and_gc" {
            assert!(
                stats.array_index_invalidations >= 2 && stats.array_index_misses >= 10,
                "expected array invalidations and misses in case {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name == "transition_slow_exit_reentry_and_try_catch_finally_abrupt" {
            assert!(
                stats.native_slow_resumes >= 2 && stats.abrupt_completions >= 5,
                "expected slow-exit resumes and abrupt completions in case {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name == "transition_sustained_slow_exit_jettison_recompilation_and_retirement" {
            assert!(
                stats.jettisons >= 3 && stats.recompilations >= 2,
                "expected auto-jettison and bounded recompilation in case {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name == "call_ic_monomorphic_direct_method_closure_args_slow_exit_and_gc" {
            assert!(
                stats.call_ic_hits >= 200
                    && stats.native_call_handoffs >= 200
                    && stats.native_call_resumes >= 200
                    && stats.abrupt_completions >= 1,
                "expected monomorphic call IC hits and abrupt completion in case {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name == "call_ic_polymorphic_megamorphic_excluded_invalidation_and_gc" {
            assert!(
                stats.call_ic_polymorphic_hits >= 100
                    && stats.call_ic_invalidations >= 2
                    && stats.call_ic_misses >= 10,
                "expected polymorphic call IC hits and invalidations in case {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name == "construct_ic_new_target_prototype_watch_returns_and_osr" {
            assert!(
                stats.construct_ic_hits >= 100
                    && stats.construct_ic_invalidations >= 2
                    && stats.native_osr_entries >= 1,
                "expected construct IC hits, prototype invalidations, and OSR in case {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name == "varargs_spread_apply_construct_no_replay_and_osr" {
            assert!(
                stats.varargs_call_hits >= 100
                    && stats.construct_ic_hits >= 30
                    && stats.varargs_call_misses >= 4
                    && stats.native_osr_entries >= 1,
                "expected varargs/spread IC hits, misses, and OSR in case {}: {:?}",
                case.name,
                stats
            );
        }
        if case.name == "bound_call_and_construct_chains_varargs_proxy_and_limits" {
            assert!(
                stats.bound_call_hits >= 150
                    && stats.construct_ic_hits >= 60
                    && stats.varargs_call_hits >= 60
                    && stats.bound_call_misses >= 4,
                "expected bound call/construct/varargs hits and misses in case {}: {:?}",
                case.name,
                stats
            );
        }
    }

    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    {
        let _ = (case.expect_osr, case.expect_slow_exit, case.expect_refusal);
        assert_eq!(stats.compiled_blocks, 0);
        assert_eq!(stats.jettisons, 0);
        assert_eq!(stats.recompilations, 0);
        assert_eq!(stats.native_entries, 0);
        assert_eq!(stats.native_osr_entries, 0);
        assert_eq!(stats.native_call_handoffs, 0);
        assert_eq!(stats.native_call_resumes, 0);
        assert_eq!(stats.direct_call_chain_entries, 0);
        assert_eq!(stats.direct_call_chain_returns, 0);
        assert_eq!(stats.direct_call_chain_deopts, 0);
        assert_eq!(stats.inlined_call_hits, 0);
        assert_eq!(stats.call_ic_hits, 0);
        assert_eq!(stats.call_ic_polymorphic_hits, 0);
        assert_eq!(stats.call_ic_misses, 0);
        assert_eq!(stats.call_ic_invalidations, 0);
        assert_eq!(stats.construct_ic_hits, 0);
        assert_eq!(stats.construct_ic_misses, 0);
        assert_eq!(stats.construct_ic_invalidations, 0);
        assert_eq!(stats.varargs_call_hits, 0);
        assert_eq!(stats.varargs_call_misses, 0);
        assert_eq!(stats.bound_call_hits, 0);
        assert_eq!(stats.bound_call_misses, 0);
        assert_eq!(stats.native_property_handoffs, 0);
        assert_eq!(stats.native_property_resumes, 0);
        assert_eq!(stats.property_cache_hits, 0);
        assert_eq!(stats.property_cache_misses, 0);
        assert_eq!(stats.property_cache_invalidations, 0);
        assert_eq!(stats.array_index_hits, 0);
        assert_eq!(stats.array_index_misses, 0);
        assert_eq!(stats.array_index_invalidations, 0);
        assert_eq!(stats.native_scope_handoffs, 0);
        assert_eq!(stats.native_scope_resumes, 0);
        assert_eq!(stats.scope_cache_hits, 0);
        assert_eq!(stats.scope_cache_misses, 0);
        assert_eq!(stats.scope_cache_invalidations, 0);
        assert_eq!(stats.native_slow_resumes, 0);
        assert_eq!(stats.abrupt_completions, 0);
    }

    (interp_out, jit_out, stats)
}

#[test]
fn differential_baseline_matches_interpreter_across_corpus() {
    let mut total_compiled = 0usize;
    let mut total_entries = 0usize;
    let mut total_osr = 0usize;
    let mut total_call_handoffs = 0usize;
    let mut total_call_resumes = 0usize;
    let mut total_slow = 0usize;
    let mut total_refused = 0usize;

    for case in CASES {
        let (_interp_out, _jit_out, stats) = run_interpreter_and_baseline(case);
        total_compiled += stats.compiled_blocks;
        total_entries += stats.native_entries;
        total_osr += stats.native_osr_entries;
        total_call_handoffs += stats.native_call_handoffs;
        total_call_resumes += stats.native_call_resumes;
        total_slow += stats.slow_exits;
        total_refused += stats.refused_blocks;
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        assert!(total_compiled >= 12, "compiled={total_compiled}");
        assert!(total_entries >= 200, "entries={total_entries}");
        assert!(total_osr >= 4, "osr={total_osr}");
        assert!(total_call_handoffs >= 200, "handoffs={total_call_handoffs}");
        assert!(total_call_resumes >= 200, "resumes={total_call_resumes}");
        assert!(total_slow >= 10, "slow={total_slow}");
        assert!(total_refused >= 1, "refused={total_refused}");
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    {
        assert_eq!(total_compiled, 0);
        assert_eq!(total_entries, 0);
        assert_eq!(total_osr, 0);
        assert_eq!(total_call_handoffs, 0);
        assert_eq!(total_call_resumes, 0);
        assert_eq!(total_slow, 0);
        let _ = total_refused;
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn differential_exact_budget_sweeps_across_mixed_calls_and_recursion() {
    use jsc_rs::interpreter;

    let scripts = [
        (
            "nested_osr_calls",
            "
            function leaf(x) { return x * 3 + 1; }
            function caller(n) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    acc = acc + leaf(i);
                }
                return acc;
            }
            caller(600);
            ",
        ),
        (
            // Reflect.get can expose a global constructor. Its presence
            // makes add1 a dynamic lookup in apply, so keep the indirect
            // getter call in a hot function whose inputs are all local.
            "polymorphic_getter_calls",
            "
            function add1(x) { return x + 1; }
            function read(fn, obj, k) { return fn(obj, k); }
            function apply(fn, obj, k) {
                var v = read(fn, obj, k);
                return add1(v);
            }
            var n = 0;
            var box = { get x() { n = n + 1; return n * 2; } };
            for (var i = 0; i < 55; i++) {
                apply(Reflect.get, { x: i }, 'x');
            }
            apply(Reflect.get, box, 'x') + apply(Reflect.get, box, 'x');
            ",
        ),
        (
            "recursive_fib",
            "
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            fib(10);
            ",
        ),
    ];

    for (name, source) in scripts {
        let utf16: Vec<u16> = source.encode_utf16().collect();
        let probe = compile(&utf16).unwrap();
        let mut low = 0usize;
        let mut high = 500_000usize;
        let expected = probe.execute_interpreted_value(high).unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match probe.execute_interpreted_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(err) => panic!("{name}: unexpected error {err:?}"),
            }
        }
        let min_budget = high;
        let mut checkpoints: Vec<usize> = (0..=25).collect();
        for frac in [4usize, 2, 4 * 3] {
            let center = if frac == 12 {
                (min_budget * 3) / 4
            } else {
                min_budget / frac
            };
            checkpoints.extend(center.saturating_sub(10)..=center.saturating_add(10));
        }
        checkpoints.extend(min_budget.saturating_sub(30)..=min_budget);
        checkpoints.sort_unstable();
        checkpoints.dedup();

        for budget in checkpoints {
            let interp = compile(&utf16).unwrap().execute_interpreted_value(budget);
            let jit_script = compile(&utf16).unwrap();
            let mut tier = BaselineTier::new(&jit_script);
            let jit = tier.execute_value(budget);
            match (interp, jit) {
                (
                    Err(interpreter::Error::BudgetExceeded(epc)),
                    Err(interpreter::Error::BudgetExceeded(apc)),
                ) => {
                    assert_eq!(
                        apc, epc,
                        "{name}: budget exhaustion pc diverged at budget={budget} (min={min_budget})"
                    );
                }
                (Ok(ev), Ok(av)) => {
                    assert_values_bit_identical(name, &ev, &av);
                    assert_values_bit_identical(name, &expected, &av);
                    assert!(
                        tier.stats().native_call_handoffs + tier.stats().inlined_call_hits >= 10,
                        "{name}: expected call handoffs or inlined leaf calls: {:?}",
                        tier.stats()
                    );
                    assert_eq!(
                        tier.stats().native_call_resumes,
                        tier.stats().native_call_handoffs,
                        "{name}: every call handoff must resume: {:?}",
                        tier.stats()
                    );
                }
                (e, a) => panic!("{name}: mismatch at budget={budget}: interp={e:?}, jit={a:?}"),
            }
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
fn differential_baseline_and_interpreter_match_pinned_native_jsc() {
    let native_jsc = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");

    for case in CASES {
        let source = full_source(case);
        let output = Command::new(&native_jsc)
            .args(["-e", &source])
            .output()
            .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "native JSC failed on case {}: {output:?}",
            case.name
        );
        let native_out = String::from_utf8(output.stdout).expect("utf-8 native JSC output");

        let (interp_out, jit_out, _stats) = run_interpreter_and_baseline(case);
        assert_eq!(
            interp_out, native_out,
            "interpreter diverged from native JSC on case {}",
            case.name
        );
        assert_eq!(
            jit_out, native_out,
            "baseline tier diverged from native JSC on case {}",
            case.name
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn differential_exact_budget_sweeps_across_property_access_and_ic() {
    use jsc_rs::interpreter;

    let scripts = [
        (
            "osr_property_loop_ic_hits",
            "
            function sumObj(o, n) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    o.v = o.v + 1;
                    acc = acc + o.v + o.k;
                }
                return acc;
            }
            var p = { k: 3 };
            var box = Object.create(p);
            box.v = 0;
            sumObj(box, 610);
            ",
        ),
        (
            "property_ic_hits_transitions_and_accessors",
            "
            function step(o, d) {
                o.n = o.n + d;
                return o.n;
            }
            var plain = { n: 1 };
            var backing = 5;
            var acc = {
                get n() { return backing; },
                set n(v) { backing = v + 1; }
            };
            var total = 0;
            for (var i = 0; i < 65; i++) {
                total = total + step(i % 12 === 0 ? acc : plain, 2);
            }
            total;
            ",
        ),
    ];

    for (name, source) in scripts {
        let utf16: Vec<u16> = source.encode_utf16().collect();
        let probe = compile(&utf16).unwrap();
        let mut low = 0usize;
        let mut high = 500_000usize;
        let expected = probe.execute_interpreted_value(high).unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match probe.execute_interpreted_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(err) => panic!("{name}: unexpected error {err:?}"),
            }
        }
        let min_budget = high;
        let mut checkpoints: Vec<usize> = (0..=25).collect();
        for frac in [4usize, 2, 12] {
            let center = if frac == 12 {
                (min_budget * 3) / 4
            } else {
                min_budget / frac
            };
            checkpoints.extend(center.saturating_sub(10)..=center.saturating_add(10));
        }
        checkpoints.extend(min_budget.saturating_sub(30)..=min_budget);
        checkpoints.sort_unstable();
        checkpoints.dedup();

        for budget in checkpoints {
            let interp = compile(&utf16).unwrap().execute_interpreted_value(budget);
            let jit_script = compile(&utf16).unwrap();
            let mut tier = BaselineTier::new(&jit_script);
            let jit = tier.execute_value(budget);
            match (interp, jit) {
                (
                    Err(interpreter::Error::BudgetExceeded(epc)),
                    Err(interpreter::Error::BudgetExceeded(apc)),
                ) => {
                    assert_eq!(
                        apc, epc,
                        "{name}: budget exhaustion pc diverged at budget={budget} (min={min_budget})"
                    );
                }
                (Ok(ev), Ok(av)) => {
                    assert_values_bit_identical(name, &ev, &av);
                    assert_values_bit_identical(name, &expected, &av);
                    let stats = tier.stats();
                    assert!(
                        stats.property_cache_hits >= 20,
                        "{name}: expected property IC hits: {stats:?}"
                    );
                    assert_eq!(
                        stats.native_property_resumes, stats.native_property_handoffs,
                        "{name}: every property handoff must resume: {stats:?}"
                    );
                }
                (e, a) => panic!("{name}: mismatch at budget={budget}: interp={e:?}, jit={a:?}"),
            }
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn differential_exact_budget_sweeps_across_captured_scopes_and_closures() {
    use jsc_rs::interpreter;

    let scripts = [
        (
            "closure_osr_outer_helper_and_property_ic",
            "
            function makeRunner(seed, cfg) {
                let acc = seed;
                function helper(x) { return x * 2 + 1; }
                return function run(n) {
                    let sum = 0;
                    for (let i = 0; i < n; i++) {
                        acc = acc + helper(1) + cfg.step;
                        cfg.count = cfg.count + 1;
                        sum = sum + acc;
                    }
                    return sum;
                };
            }
            let r = makeRunner(3, { step: 2, count: 0 });
            r(540);
            ",
        ),
        (
            "closure_tdz_reenter_and_megamorphic",
            "
            function makeSlot(seed) {
                let v = seed;
                return function inc(d) { v = v + d; return v; };
            }
            let list = [];
            for (let k = 0; k < 5; k++) list.push(makeSlot(k));
            let total = 0;
            for (let i = 0; i < 70; i++) {
                total = total + list[i % 5](1);
            }
            total;
            ",
        ),
    ];

    for (name, source) in scripts {
        let utf16: Vec<u16> = source.encode_utf16().collect();
        let probe = compile(&utf16).unwrap();
        let mut low = 0usize;
        let mut high = 500_000usize;
        let expected = probe.execute_interpreted_value(high).unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match probe.execute_interpreted_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(err) => panic!("{name}: unexpected error {err:?}"),
            }
        }
        let min_budget = high;
        let mut checkpoints: Vec<usize> = (0..=25).collect();
        for frac in [4usize, 2, 12] {
            let center = if frac == 12 {
                (min_budget * 3) / 4
            } else {
                min_budget / frac
            };
            checkpoints.extend(center.saturating_sub(10)..=center.saturating_add(10));
        }
        checkpoints.extend(min_budget.saturating_sub(30)..=min_budget);
        checkpoints.sort_unstable();
        checkpoints.dedup();

        for budget in checkpoints {
            let interp = compile(&utf16).unwrap().execute_interpreted_value(budget);
            let jit_script = compile(&utf16).unwrap();
            let mut tier = BaselineTier::new(&jit_script);
            let jit = tier.execute_value(budget);
            match (interp, jit) {
                (
                    Err(interpreter::Error::BudgetExceeded(epc)),
                    Err(interpreter::Error::BudgetExceeded(apc)),
                ) => {
                    assert_eq!(
                        apc, epc,
                        "{name}: budget exhaustion pc diverged at budget={budget} (min={min_budget})"
                    );
                }
                (Ok(ev), Ok(av)) => {
                    assert_values_bit_identical(name, &ev, &av);
                    assert_values_bit_identical(name, &expected, &av);
                    let stats = tier.stats();
                    assert!(
                        stats.scope_cache_hits >= 12,
                        "{name}: expected guarded scope hits: {stats:?}"
                    );
                    assert_eq!(
                        stats.native_scope_resumes, stats.native_scope_handoffs,
                        "{name}: every scope handoff must resume: {stats:?}"
                    );
                }
                (e, a) => panic!("{name}: mismatch at budget={budget}: interp={e:?}, jit={a:?}"),
            }
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn differential_exact_budget_sweeps_across_arrays_slow_resumes_and_try_catch() {
    use jsc_rs::interpreter;

    let scripts = [
        (
            "dense_array_osr_and_length_ic",
            "
            function scan(arr) {
                let s = 0;
                for (let i = 0; i < arr.length; i++) {
                    arr[i] = arr[i] + 1;
                    s += arr[i];
                }
                return s;
            }
            let a = [];
            for (let k = 0; k < 28; k++) a[k] = k;
            let total = 0;
            for (let r = 0; r < 14; r++) total += scan(a);
            total;
            ",
        ),
        (
            "slow_exit_valueof_resume_and_try_catch_finally",
            "
            function boom(x) {
                if (x === 3) throw 41;
                return x + 2;
            }
            function step(x, obj) {
                let head = x + 5;
                let out = 0;
                try {
                    out = boom(head % 5) + obj.k;
                } catch (e) {
                    out = e;
                } finally {
                    out += 7;
                }
                return out;
            }
            let obj = { k: 3 };
            let sum = 0;
            for (let i = 0; i < 45; i++) sum += step(i, obj);
            let calls = 0;
            let box = { valueOf() { calls++; return 13; } };
            sum + step(box, obj) + calls * 100;
            ",
        ),
    ];

    for (name, source) in scripts {
        let utf16: Vec<u16> = source.encode_utf16().collect();
        let probe = compile(&utf16).unwrap();
        let mut low = 0usize;
        let mut high = 500_000usize;
        let expected = probe.execute_interpreted_value(high).unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match probe.execute_interpreted_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(err) => panic!("{name}: unexpected error {err:?}"),
            }
        }
        let min_budget = high;
        let mut checkpoints: Vec<usize> = (0..=25).collect();
        for frac in [4usize, 2, 12] {
            let center = if frac == 12 {
                (min_budget * 3) / 4
            } else {
                min_budget / frac
            };
            checkpoints.extend(center.saturating_sub(10)..=center.saturating_add(10));
        }
        checkpoints.extend(min_budget.saturating_sub(30)..=min_budget);
        checkpoints.sort_unstable();
        checkpoints.dedup();

        for budget in checkpoints {
            let interp = compile(&utf16).unwrap().execute_interpreted_value(budget);
            let jit_script = compile(&utf16).unwrap();
            let mut tier = BaselineTier::new(&jit_script);
            let jit = tier.execute_value(budget);
            match (interp, jit) {
                (
                    Err(interpreter::Error::BudgetExceeded(epc)),
                    Err(interpreter::Error::BudgetExceeded(apc)),
                ) => {
                    assert_eq!(
                        apc, epc,
                        "{name}: budget exhaustion pc diverged at budget={budget} (min={min_budget})"
                    );
                }
                (Ok(ev), Ok(av)) => {
                    assert_values_bit_identical(name, &ev, &av);
                    assert_values_bit_identical(name, &expected, &av);
                    let stats = tier.stats();
                    assert!(
                        stats.compiled_blocks >= 1,
                        "{name}: expected compiled block: {stats:?}"
                    );
                }
                (e, a) => panic!("{name}: mismatch at budget={budget}: interp={e:?}, jit={a:?}"),
            }
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn differential_exact_budget_sweeps_across_monomorphic_and_polymorphic_call_ic() {
    use jsc_rs::interpreter;

    let scripts = [
        (
            "monomorphic_recursive_and_try_catch_call_ic",
            "
            function addBias(x) { return this.bias + x; }
            function makeStep(seed) {
                let s = seed;
                return function(d) { s += d; return s; };
            }
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            function driver(o, fn, x) {
                let res = 0;
                try {
                    res = o.add(x) + fn(x);
                    if (x === 4) throw 13;
                } catch (e) {
                    res += e;
                } finally {
                    res += 1;
                }
                return res;
            }
            let obj = { bias: 5, add: addBias };
            let st = makeStep(2);
            let total = 0;
            for (let i = 0; i < 60; i++) total += driver(obj, st, i % 5);
            total + fib(9);
            ",
            false,
        ),
        (
            "polymorphic_four_way_call_ic_and_catch",
            "
            function f1(x) { return x + 1; }
            function f2(x) { return x * 2; }
            function f3(x) { if (x === 3) throw 17; return x + 5; }
            function f4(x) { return x + 9; }
            function dispatch(fns, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    try {
                        s += fns[i % 4](i % 5);
                    } catch (e) {
                        s += e;
                    }
                }
                return s;
            }
            let fns = [f1, f2, f3, f4];
            let acc = 0;
            for (let r = 0; r < 30; r++) acc += dispatch(fns, 12);
            acc;
            ",
            true,
        ),
    ];

    for (name, source, expect_poly) in scripts {
        let utf16: Vec<u16> = source.encode_utf16().collect();
        let probe = compile(&utf16).unwrap();
        let mut low = 0usize;
        let mut high = 500_000usize;
        let expected = probe.execute_interpreted_value(high).unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match probe.execute_interpreted_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(err) => panic!("{name}: unexpected error {err:?}"),
            }
        }
        let min_budget = high;
        let mut checkpoints: Vec<usize> = (0..=25).collect();
        for frac in [4usize, 2, 12] {
            let center = if frac == 12 {
                (min_budget * 3) / 4
            } else {
                min_budget / frac
            };
            checkpoints.extend(center.saturating_sub(10)..=center.saturating_add(10));
        }
        checkpoints.extend(min_budget.saturating_sub(30)..=min_budget);
        checkpoints.sort_unstable();
        checkpoints.dedup();

        for budget in checkpoints {
            let interp = compile(&utf16).unwrap().execute_interpreted_value(budget);
            let jit_script = compile(&utf16).unwrap();
            let mut tier = BaselineTier::new(&jit_script);
            let jit = tier.execute_value(budget);
            match (interp, jit) {
                (
                    Err(interpreter::Error::BudgetExceeded(epc)),
                    Err(interpreter::Error::BudgetExceeded(apc)),
                ) => {
                    assert_eq!(
                        apc, epc,
                        "{name}: budget exhaustion pc diverged at budget={budget} (min={min_budget})"
                    );
                }
                (Ok(ev), Ok(av)) => {
                    assert_values_bit_identical(name, &ev, &av);
                    assert_values_bit_identical(name, &expected, &av);
                    let stats = tier.stats();
                    assert!(
                        stats.call_ic_hits >= 40,
                        "{name}: expected call IC hits: {stats:?}"
                    );
                    if expect_poly {
                        assert!(
                            stats.call_ic_polymorphic_hits >= 40,
                            "{name}: expected polymorphic call IC hits: {stats:?}"
                        );
                    }
                }
                (e, a) => panic!("{name}: mismatch at budget={budget}: interp={e:?}, jit={a:?}"),
            }
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn differential_exact_budget_sweeps_across_construct_varargs_and_bound_calls() {
    use jsc_rs::interpreter;

    let scripts = [
        (
            "construct_prototype_watch_and_object_returns",
            "
            function C(x) {
                this.v = x + 1;
                if (x === 3) throw 19;
                if (x === 4) return { v: 50 };
                return 7;
            }
            C.prototype.k = 10;
            function build(n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    if (i === 15) C.prototype = { k: 20 };
                    try {
                        let o = new C(i % 5);
                        s += o.v + (o.k === undefined ? 0 : o.k);
                    } catch (e) {
                        s += e;
                    }
                }
                return s;
            }
            let acc = 0;
            for (let r = 0; r < 20; r++) acc += build(25);
            acc;
            ",
            true,
            false,
            false,
        ),
        (
            "varargs_spread_and_bound_chain_calls",
            "
            function f(a, b, c) { return this.k + (a | 0) + (b | 0) + (c | 0); }
            function C(a, b) { this.s = (a | 0) + (b | 0); }
            let fb = f.bind({ k: 5 }, 1).bind({ k: 99 }, 2);
            let cb = C.bind(null, 10);
            function run(arr, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    s += fb(...arr);
                    s += (new cb(...arr)).s;
                }
                return s;
            }
            let arr = [3];
            let acc = 0;
            for (let r = 0; r < 25; r++) acc += run(arr, 12);
            acc;
            ",
            true,
            true,
            true,
        ),
    ];

    for (name, source, expect_ctor, expect_varargs, expect_bound) in scripts {
        let utf16: Vec<u16> = source.encode_utf16().collect();
        let probe = compile(&utf16).unwrap();
        let mut low = 0usize;
        let mut high = 500_000usize;
        let expected = probe.execute_interpreted_value(high).unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match probe.execute_interpreted_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(err) => panic!("{name}: unexpected error {err:?}"),
            }
        }
        let min_budget = high;
        let mut checkpoints: Vec<usize> = (0..=25).collect();
        for frac in [4usize, 2, 12] {
            let center = if frac == 12 {
                (min_budget * 3) / 4
            } else {
                min_budget / frac
            };
            checkpoints.extend(center.saturating_sub(10)..=center.saturating_add(10));
        }
        checkpoints.extend(min_budget.saturating_sub(30)..=min_budget);
        checkpoints.sort_unstable();
        checkpoints.dedup();

        for budget in checkpoints {
            let interp = compile(&utf16).unwrap().execute_interpreted_value(budget);
            let jit_script = compile(&utf16).unwrap();
            let mut tier = BaselineTier::new(&jit_script);
            let jit = tier.execute_value(budget);
            match (interp, jit) {
                (
                    Err(interpreter::Error::BudgetExceeded(epc)),
                    Err(interpreter::Error::BudgetExceeded(apc)),
                ) => {
                    assert_eq!(
                        apc, epc,
                        "{name}: budget exhaustion pc diverged at budget={budget} (min={min_budget})"
                    );
                }
                (Ok(ev), Ok(av)) => {
                    assert_values_bit_identical(name, &ev, &av);
                    assert_values_bit_identical(name, &expected, &av);
                    let stats = tier.stats();
                    if expect_ctor {
                        assert!(
                            stats.construct_ic_hits >= 20,
                            "{name}: expected construct IC hits: {stats:?}"
                        );
                    }
                    if expect_varargs {
                        assert!(
                            stats.varargs_call_hits >= 20,
                            "{name}: expected varargs call hits: {stats:?}"
                        );
                    }
                    if expect_bound {
                        assert!(
                            stats.bound_call_hits >= 20,
                            "{name}: expected bound call hits: {stats:?}"
                        );
                    }
                }
                (e, a) => panic!("{name}: mismatch at budget={budget}: interp={e:?}, jit={a:?}"),
            }
        }
    }
}

#[test]
fn differential_construct_varargs_and_bound_match_interpreter() {
    let mut ran = 0usize;
    for case in CASES {
        if matches!(
            case.name,
            "construct_ic_new_target_prototype_watch_returns_and_osr"
                | "varargs_spread_apply_construct_no_replay_and_osr"
                | "bound_call_and_construct_chains_varargs_proxy_and_limits"
        ) {
            let _ = run_interpreter_and_baseline(case);
            ran += 1;
        }
    }
    assert_eq!(ran, 3);
}

#[test]
#[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
fn differential_construct_varargs_and_bound_match_pinned_native_jsc() {
    let native_jsc = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let mut ran = 0usize;
    for case in CASES {
        if matches!(
            case.name,
            "construct_ic_new_target_prototype_watch_returns_and_osr"
                | "varargs_spread_apply_construct_no_replay_and_osr"
                | "bound_call_and_construct_chains_varargs_proxy_and_limits"
        ) {
            let source = full_source(case);
            let output = Command::new(&native_jsc)
                .args(["-e", &source])
                .output()
                .expect("launch native JSC");
            assert!(
                output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
                "native JSC failed on case {}: {output:?}",
                case.name
            );
            let native_out = String::from_utf8(output.stdout).expect("utf-8 native JSC output");
            let (interp_out, jit_out, _stats) = run_interpreter_and_baseline(case);
            assert_eq!(
                interp_out, native_out,
                "interpreter vs native: {}",
                case.name
            );
            assert_eq!(jit_out, native_out, "baseline vs native: {}", case.name);
            ran += 1;
        }
    }
    assert_eq!(ran, 3);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn differential_call_chaining_and_scalar_inlining_match_interpreter() {
    let cases: &[(&str, &str)] = &[
        (
            "warmed_32x128_inlined_fg",
            "
            function g(a, b) { return (a + b) & 65535; }
            function f(x) {
                for (var i = 0; i < 128; i++) x = g(x, i);
                return x;
            }
            var x = 0;
            for (var w = 0; w < 8; w++) x = f(x);
            x = 0;
            for (var r = 0; r < 32; r++) x = f(x);
            print('fg', x);
            x;
            ",
        ),
        (
            "direct_chaining_poly_deopt_and_dag_inlining",
            "
            function clamp(x, lo, hi) {
                if (x < lo) return lo;
                if (x > hi) return hi;
                return x;
            }
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            function p0(a, b) { return clamp(a + b, 0, 500); }
            function p1(a, b) { return clamp(a - b, -500, 500); }
            function p2(a, b) { return (a ^ b) & 1023; }
            function p3(a, b) { return (a + b * 2) & 1023; }
            function polyDriver(f0, f1, f2, f3, n) {
                let acc = 0;
                for (let i = 0; i < n; i++) {
                    let k = i & 3;
                    let fn = k === 0 ? f0 : (k === 1 ? f1 : (k === 2 ? f2 : f3));
                    acc = acc + fn(i, 7);
                }
                return acc;
            }
            function leafThrow(v, fail) {
                if (fail) throw new RangeError('boom:' + v);
                return v + 5;
            }
            function midThrow(v, fail) {
                return leafThrow(v, fail) + 1;
            }
            let rFib = fib(13);
            let rPoly = polyDriver(p0, p1, p2, p3, 640);
            let rWarm = 0;
            for (let j = 0; j < 60; j++) rWarm = rWarm + midThrow(j, false);
            let rSlow = midThrow('ok:', false);
            let rCaught = '';
            try {
                midThrow(9, true);
            } catch (e) {
                rCaught = e.name + ':' + e.message;
            }
            let rOverflow = clamp(1073741824 + 1073741824, 0, 1000);
            let rDepth = 0;
            function depthLeaf(d) {
                if (d === 0) return clamp(19, 0, 100);
                return depthLeaf(d - 1);
            }
            let rOk = depthLeaf(240);
            try {
                depthLeaf(260);
            } catch (e) {
                if (e.name === 'RangeError') rDepth = 1;
            }
            print('mixed', rFib, rPoly, rWarm, rSlow, rCaught, rOverflow, rOk, rDepth);
            rFib + rPoly + rWarm + rOverflow + rOk + rDepth;
            ",
        ),
    ];

    for (name, source) in cases {
        let utf16: Vec<u16> = source.encode_utf16().collect();
        let mut interp_out = String::new();
        let expected = compile(&utf16)
            .unwrap()
            .execute_interpreted_with_output_result(8_000_000, |args| {
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        interp_out.push(' ');
                    }
                    interp_out.push_str(&a.to_string());
                }
                interp_out.push('\n');
                Ok(())
            })
            .unwrap();

        let jit_script = compile(&utf16).unwrap();
        let mut jit_out = String::new();
        let mut tier = BaselineTier::new(&jit_script);
        let actual = tier
            .execute_value_with_output(8_000_000, |args| {
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        jit_out.push(' ');
                    }
                    jit_out.push_str(&a.to_string());
                }
                jit_out.push('\n');
            })
            .unwrap();
        assert_values_bit_identical(name, &expected, &actual);
        assert_eq!(jit_out, interp_out, "{name}");
        let stats = tier.stats();
        if *name == "warmed_32x128_inlined_fg" {
            assert!(stats.inlined_call_hits >= 4096, "{name}: {stats:?}");
            assert_eq!(stats.native_call_handoffs, 0, "{name}: {stats:?}");
        } else {
            assert!(
                stats.direct_call_chain_entries >= 500
                    && stats.direct_call_chain_returns >= 500
                    && stats.direct_call_chain_deopts >= 2
                    && stats.inlined_call_hits >= 200,
                "{name}: {stats:?}"
            );
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
fn differential_call_chaining_and_scalar_inlining_match_pinned_native_jsc() {
    let native_jsc = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let cases: &[(&str, &str)] = &[
        (
            "warmed_32x128_inlined_fg",
            "function g(a,b){return (a+b)&65535;} \
             function f(x){for(var i=0;i<128;i++)x=g(x,i);return x;} \
             for(var w=0;w<8;w++)f(w); \
             var x=0; for(var r=0;r<32;r++)x=f(x); \
             print('fg', x);",
        ),
        (
            "chaining_inlining_deopt_and_overflow",
            "function clamp(x,lo,hi){if(x<lo)return lo;if(x>hi)return hi;return x;} \
             function fib(n){if(n<=1)return n;return fib(n-1)+fib(n-2);} \
             function p0(a,b){return clamp(a+b,0,500);} \
             function p1(a,b){return clamp(a-b,-500,500);} \
             function poly(f0,f1,n){var s=0;for(var i=0;i<n;i++)s=s+((i&1)?f1(i,3):f0(i,3));return s;} \
             function leaf(v,bad){if(bad)throw new TypeError('e:'+v);return v+2;} \
             function mid(v,bad){return leaf(v,bad)+1;} \
             var a=fib(12), b=poly(p0,p1,600), c=0; \
             for(var j=0;j<60;j++)c=c+mid(j,false); \
             var s=mid('hi',false), msg=''; \
             try{mid(4,true);}catch(e){msg=e.name+':'+e.message;} \
             print('chain', a, b, c, s, msg);",
        ),
        (
            "mixed_numeric_double_arg_shapes_and_two_level_inlining",
            "function dblLeaf(a,b=0.5){let q=(a+b)*0.5;if(q!==q)return -0;return q>50?q-2.5:q+1.25;} \
             function dupLeaf(a,a){return a===undefined?-7:a*3+0.5;} \
             function aliasMut(a,b){a=a+b;b=a-b*2;return a*10+b;} \
             function midTwo(x,y,flag){if(!flag)return dblLeaf(x);return dblLeaf(x,y)+dblLeaf(y,1.5);} \
             function hotRun(n){let s=0;for(let i=0;i<n;i++){let x=i+0.25;s=s+midTwo(x,i&7,(i&1)===0)+dupLeaf(x)+dupLeaf(x,i,99)+aliasMut(i,i);}return s;} \
             let sum=0; for(let w=0;w<6;w++)sum=sum+hotRun(80); \
             let nz=dblLeaf(0/0,1), inf=1/dblLeaf(0/0,1); \
             let hits=0, obj={valueOf(){hits++;return 2.5;}}; \
             let bail1=midTwo(4,obj,true), bail2=midTwo('x',2,true); \
             print('mixed2', sum, Object.is(nz,-0), inf===-Infinity, bail1, bail2, hits);",
        ),
        (
            "paired_diamond_monomorphic_composition_and_direct_return",
            "function diamond(a,b,f){let t;if(f){t=(a+b)*0.5;}else{t=(a-b)*0.25+1.5;}return t+1;} \
             function id(a){return a;} \
             function sec(a,b){return b;} \
             function alt(a,b){return a-b+7;} \
             function comp(f,g,n){let s=1.5;for(let i=0;i<n;i++)s=f(g(s,i&7,(i&1)===0),i&3,true);return s;} \
             let c1=0; for(let r=0;r<12;r++)c1=c1+comp(diamond,diamond,64); \
             let c2=comp(alt,diamond,8); \
             let ovf=diamond(2147483647,1,true); \
             let nz=Object.is(-0, (0*-1)); \
             let nanOk=diamond(NaN,1,true); \
             let rec=0; function dr(fn,n){return n<=0?1:fn(fn,n-1)+1;} \
             for(let k=0;k<40;k++)rec=dr(dr,3); \
             print('paired_m4', c1, c2, ovf, nz, nanOk!==nanOk, id(9,8,7), sec(1), rec);",
        ),
        (
            "guarded_early_return_scalar_helpers_and_constant_remat",
            "function emin(a,b){if(a<b)return a;return b;} \
             function emax(a,b){if(a>b)return a;return b;} \
             function esel(c,a,b){if(c)return a;return b;} \
             function scale(a,t){let half=0.5;let two=2;return a*half+t*two;} \
             function drive(n){let s=0.5;for(let i=0;i<n;i++){s=emin(s+i*0.25,7.5);s=emax(s,-3.25);s=esel((i&1)===0,s,-0.0);s=scale(s,i&3);}return s;} \
             let r=0; for(let k=0;k<10;k++)r=r+drive(120); \
             let ovf=emin(2147483647,1)+emax(-2147483648,0); \
             let nan1=esel(false,NaN,-0.0); \
             let nz1=Object.is(esel(false,1,-0.0),-0.0); \
             let nz2=Object.is(emin(-0.0,0),-0.0); \
             let nz3=Object.is(scale(-0.0,0),-0.0); \
             let inf=emax(Infinity,1)===Infinity; \
             print('early_native', r, ovf, nan1!==nan1, nz1, nz2, nz3, inf);",
        ),
    ];
    for (name, source) in cases {
        let output = Command::new(&native_jsc)
            .args(["-e", source])
            .output()
            .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "native JSC failed on {name}: {output:?}"
        );
        let native_out = String::from_utf8(output.stdout).expect("utf-8");

        let utf16: Vec<u16> = source.encode_utf16().collect();
        let mut interp_out = String::new();
        compile(&utf16)
            .unwrap()
            .execute_interpreted_with_output_result(8_000_000, |args| {
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        interp_out.push(' ');
                    }
                    interp_out.push_str(&a.to_string());
                }
                interp_out.push('\n');
                Ok(())
            })
            .unwrap();
        let jit_script = compile(&utf16).unwrap();
        let mut jit_out = String::new();
        let mut tier = BaselineTier::new(&jit_script);
        tier.execute_value_with_output(8_000_000, |args| {
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    jit_out.push(' ');
                }
                jit_out.push_str(&a.to_string());
            }
            jit_out.push('\n');
        })
        .unwrap();

        assert_eq!(interp_out, native_out, "interp vs native: {name}");
        assert_eq!(jit_out, native_out, "baseline vs native: {name}");
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn baseline_call_chaining_and_inlining_timing_evidence() {
    use std::time::Instant;

    // Warmed 32 calls to f(x) calling g(x, i) 128 times (4,096 calls total).
    let inlined_src = "
        function g(a, b) { return (a + b) & 65535; }
        function f(x) {
            for (var i = 0; i < 128; i++) x = g(x, i);
            return x;
        }
        var x = 0;
        for (var r = 0; r < 32; r++) x = f(x);
        x;
    ";
    let utf16: Vec<u16> = inlined_src.encode_utf16().collect();
    let interp_script = compile(&utf16).unwrap();
    let jit_script = compile(&utf16).unwrap();
    let mut tier = BaselineTier::new(&jit_script);

    // Warm up both scripts once before timing the exact 32x128 (4,096-call) run.
    let expected = interp_script.execute_interpreted_value(5_000_000).unwrap();
    assert_eq!(tier.execute_value(5_000_000).unwrap(), expected);

    let inlined_before = tier.stats().inlined_call_hits;
    let handoffs_before = tier.stats().native_call_handoffs;

    let t_interp = Instant::now();
    let interp_val = interp_script.execute_interpreted_value(5_000_000).unwrap();
    let interp_us = t_interp.elapsed().as_micros();

    let t_jit = Instant::now();
    let jit_val = tier.execute_value(5_000_000).unwrap();
    let jit_us = t_jit.elapsed().as_micros();

    assert_values_bit_identical("timed_32x128_inlined", &interp_val, &jit_val);
    let delta_inlined = tier.stats().inlined_call_hits - inlined_before;
    let delta_handoffs = tier.stats().native_call_handoffs - handoffs_before;
    assert_eq!(delta_inlined, 4096, "expected exact 4096 inlined calls");
    assert_eq!(
        delta_handoffs, 0,
        "expected zero call handoffs on warmed 32x128 loop"
    );

    // Also measure dynamic monomorphic callee parameter `f(g, x)`: with guarded monomorphic
    // dynamic inlining, `f` specializes on `g`'s identity without persistent references and
    // eliminates all 4,096 call handoffs!
    let dyn_mono_src = "
        function g(a, b) { return (a + b) & 65535; }
        function f(fn, x) {
            for (var i = 0; i < 128; i++) x = fn(x, i);
            return x;
        }
        var x = 0;
        for (var r = 0; r < 32; r++) x = f(g, x);
        x;
    ";
    let d_utf16: Vec<u16> = dyn_mono_src.encode_utf16().collect();
    let d_interp_script = compile(&d_utf16).unwrap();
    let d_jit_script = compile(&d_utf16).unwrap();
    let mut d_tier = BaselineTier::new(&d_jit_script);
    let d_expected = d_interp_script
        .execute_interpreted_value(5_000_000)
        .unwrap();
    assert_eq!(d_tier.execute_value(5_000_000).unwrap(), d_expected);

    let d_inl_before = d_tier.stats().inlined_call_hits;
    let d_ho_before = d_tier.stats().native_call_handoffs;
    let t_dyn_mono = Instant::now();
    let d_jit_val = d_tier.execute_value(5_000_000).unwrap();
    let dyn_mono_us = t_dyn_mono.elapsed().as_micros();

    assert_values_bit_identical("timed_32x128_dyn_mono", &d_expected, &d_jit_val);
    let delta_dyn_inl = d_tier.stats().inlined_call_hits - d_inl_before;
    let delta_dyn_ho = d_tier.stats().native_call_handoffs - d_ho_before;
    assert_eq!(
        delta_dyn_inl, 4096,
        "expected exact 4096 guarded monomorphic inlined calls on dynamic callee loop"
    );
    assert_eq!(
        delta_dyn_ho, 0,
        "expected zero call handoffs on warmed monomorphic dynamic callee loop"
    );

    // Also measure non-inlined direct guarded native call chaining (polymorphic single call site).
    let chained_src = "
        function g0(a, b) { return (a + b) & 65535; }
        function g1(a, b) { return (a + b) & 65535; }
        function f(f0, f1, x) {
            for (var i = 0; i < 128; i++) {
                var cb = (i & 1) === 0 ? f0 : f1;
                x = cb(x, i);
            }
            return x;
        }
        var x = 0;
        for (var r = 0; r < 32; r++) x = f(g0, g1, x);
        x;
    ";
    let c_utf16: Vec<u16> = chained_src.encode_utf16().collect();
    let c_interp_script = compile(&c_utf16).unwrap();
    let c_jit_script = compile(&c_utf16).unwrap();
    let mut c_tier = BaselineTier::new(&c_jit_script);
    let c_expected = c_interp_script
        .execute_interpreted_value(5_000_000)
        .unwrap();
    assert_eq!(c_tier.execute_value(5_000_000).unwrap(), c_expected);

    let chain_before = c_tier.stats().direct_call_chain_entries;
    let chain_inl_before = c_tier.stats().inlined_call_hits;
    let t_chain = Instant::now();
    let c_jit_val = c_tier.execute_value(5_000_000).unwrap();
    let chain_us = t_chain.elapsed().as_micros();

    assert_values_bit_identical("timed_32x128_chained", &c_expected, &c_jit_val);
    let delta_chained = c_tier.stats().direct_call_chain_entries - chain_before;
    let delta_chain_inl = c_tier.stats().inlined_call_hits - chain_inl_before;
    // The alternating site now specializes a bounded second identity, so part or all of the
    // 4,096 calls inline instead of chaining. Every call must still be accounted for once.
    assert_eq!(
        delta_chained + delta_chain_inl,
        4096,
        "expected exactly 4096 inlined-or-chained calls on the polymorphic site"
    );
    assert!(
        delta_chain_inl > 0,
        "bounded second identity must inline at least one alternating target"
    );

    eprintln!(
        "TIMING_32x128: interp={interp_us}us direct_chain={chain_us}us dyn_mono_inlined={dyn_mono_us}us inlined={jit_us}us (res={jit_val}, chained={delta_chained}, chain_inlined={delta_chain_inl}, dyn_inlined={delta_dyn_inl}, inlined={delta_inlined})"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn baseline_mixed_numeric_and_two_level_inlining_timing_and_guard_matrix() {
    use std::time::Instant;

    // Workload A: Mixed Int32/double + default parameter + boolean branch leaf (32 x 128 = 4,096 calls).
    let mixed_inlined_src = "
        function step(a, b = 0.5, flag = true) {
            if (!flag) return -a;
            let q = (a + b) * 0.5;
            return q > 100 ? q - 50.25 : q + 1.25;
        }
        function drive(x) {
            for (let i = 0; i < 128; i++) {
                x = step(x, (i & 7) + 0.25, (i & 15) !== 0);
            }
            return x;
        }
        let x = 0.5;
        for (let r = 0; r < 32; r++) x = drive(x);
        x;
    ";
    let mixed_chained_src = "
        function step(a, b = 0.5, flag = true) {
            if (!flag) return -a;
            let q = (a + b) * 0.5;
            return q > 100 ? q - 50.25 : q + 1.25;
        }
        function drive(fn, x) {
            for (let i = 0; i < 128; i++) {
                x = fn(x, (i & 7) + 0.25, (i & 15) !== 0);
            }
            return x;
        }
        let x = 0.5;
        for (let r = 0; r < 32; r++) x = drive(step, x);
        x;
    ";
    let mi_utf16: Vec<u16> = mixed_inlined_src.encode_utf16().collect();
    let mc_utf16: Vec<u16> = mixed_chained_src.encode_utf16().collect();
    let mi_interp = compile(&mi_utf16).unwrap();
    let mi_jit = compile(&mi_utf16).unwrap();
    let mc_jit = compile(&mc_utf16).unwrap();
    let mut mi_tier = BaselineTier::new(&mi_jit);
    let mut mc_tier = BaselineTier::new(&mc_jit);

    let mi_expected = mi_interp.execute_interpreted_value(8_000_000).unwrap();
    assert_values_bit_identical(
        "mixed_warm",
        &mi_expected,
        &mi_tier.execute_value(8_000_000).unwrap(),
    );
    assert_values_bit_identical(
        "mixed_chain_warm",
        &mi_expected,
        &mc_tier.execute_value(8_000_000).unwrap(),
    );

    let mi_inl_before = mi_tier.stats().inlined_call_hits;
    let mi_ho_before = mi_tier.stats().native_call_handoffs;
    let mc_ho_before = mc_tier.stats().native_call_handoffs;
    let mc_inl_before = mc_tier.stats().inlined_call_hits;

    let t0 = Instant::now();
    let mi_interp_val = mi_interp.execute_interpreted_value(8_000_000).unwrap();
    let mi_interp_us = t0.elapsed().as_micros();

    let t1 = Instant::now();
    let mc_val = mc_tier.execute_value(8_000_000).unwrap();
    let mc_us = t1.elapsed().as_micros();

    let t2 = Instant::now();
    let mi_val = mi_tier.execute_value(8_000_000).unwrap();
    let mi_us = t2.elapsed().as_micros();

    assert_values_bit_identical("mixed_32x128_dyn_mono", &mi_interp_val, &mc_val);
    assert_values_bit_identical("mixed_32x128_inlined", &mi_interp_val, &mi_val);
    let mi_delta_inl = mi_tier.stats().inlined_call_hits - mi_inl_before;
    let mi_delta_ho = mi_tier.stats().native_call_handoffs - mi_ho_before;
    let mc_delta_ho = mc_tier.stats().native_call_handoffs - mc_ho_before;
    let mc_delta_inl = mc_tier.stats().inlined_call_hits - mc_inl_before;
    assert_eq!(mi_delta_inl, 4096);
    assert_eq!(mi_delta_ho, 0);
    assert_eq!(mc_delta_ho, 0);
    assert_eq!(mc_delta_inl, 4096);

    // Workload B: Bounded two-level outer -> mid -> 2x leaf (32 x 128 = 4,096 mid + 8,192 leaf = 12,288 calls).
    let two_inlined_src = "
        function leaf(a, b) { return ((a + b) & 65535) + 1; }
        function mid(x, y) { return leaf(x, y) + leaf(y, 3); }
        function outer(x) {
            for (let i = 0; i < 128; i++) x = mid(x, i);
            return x;
        }
        let x = 0;
        for (let r = 0; r < 32; r++) x = outer(x);
        x;
    ";
    let two_chained_src = "
        function leaf(a, b) { return ((a + b) & 65535) + 1; }
        function mid(x, y) { return leaf(x, y) + leaf(y, 3); }
        function outer(fn, x) {
            for (let i = 0; i < 128; i++) x = fn(x, i);
            return x;
        }
        let x = 0;
        for (let r = 0; r < 32; r++) x = outer(mid, x);
        x;
    ";
    let ti_utf16: Vec<u16> = two_inlined_src.encode_utf16().collect();
    let tc_utf16: Vec<u16> = two_chained_src.encode_utf16().collect();
    let ti_interp = compile(&ti_utf16).unwrap();
    let ti_jit = compile(&ti_utf16).unwrap();
    let tc_jit = compile(&tc_utf16).unwrap();
    let mut ti_tier = BaselineTier::new(&ti_jit);
    let mut tc_tier = BaselineTier::new(&tc_jit);

    let ti_expected = ti_interp.execute_interpreted_value(8_000_000).unwrap();
    assert_values_bit_identical(
        "two_warm",
        &ti_expected,
        &ti_tier.execute_value(8_000_000).unwrap(),
    );
    assert_values_bit_identical(
        "two_chain_warm",
        &ti_expected,
        &tc_tier.execute_value(8_000_000).unwrap(),
    );

    let ti_inl_before = ti_tier.stats().inlined_call_hits;
    let ti_ho_before = ti_tier.stats().native_call_handoffs;
    let tc_ho_before = tc_tier.stats().native_call_handoffs;
    let tc_inl_before = tc_tier.stats().inlined_call_hits;

    let t3 = Instant::now();
    let ti_interp_val = ti_interp.execute_interpreted_value(8_000_000).unwrap();
    let ti_interp_us = t3.elapsed().as_micros();

    let t4 = Instant::now();
    let tc_val = tc_tier.execute_value(8_000_000).unwrap();
    let tc_us = t4.elapsed().as_micros();

    let t5 = Instant::now();
    let ti_val = ti_tier.execute_value(8_000_000).unwrap();
    let ti_us = t5.elapsed().as_micros();

    assert_values_bit_identical("two_level_32x128_dyn_mono", &ti_interp_val, &tc_val);
    assert_values_bit_identical("two_level_32x128_inlined", &ti_interp_val, &ti_val);
    let ti_delta_inl = ti_tier.stats().inlined_call_hits - ti_inl_before;
    let ti_delta_ho = ti_tier.stats().native_call_handoffs - ti_ho_before;
    let tc_delta_ho = tc_tier.stats().native_call_handoffs - tc_ho_before;
    let tc_delta_inl = tc_tier.stats().inlined_call_hits - tc_inl_before;
    assert_eq!(ti_delta_inl, 12_288);
    assert_eq!(ti_delta_ho, 0);
    assert_eq!(tc_delta_ho, 0);
    assert_eq!(tc_delta_inl, 12_288);

    eprintln!(
        "TIMING_MIXED_DOUBLE_32x128: interp={mi_interp_us}us dyn_mono_inlined={mc_us}us inlined={mi_us}us (handoffs {mc_delta_ho}->{mi_delta_ho}, dyn_inlined={mc_delta_inl}, inlined={mi_delta_inl}, res={mi_val})"
    );
    eprintln!(
        "TIMING_TWO_LEVEL_32x128: interp={ti_interp_us}us dyn_mono_inlined={tc_us}us inlined={ti_us}us (handoffs {tc_delta_ho}->{ti_delta_ho}, dyn_inlined={tc_delta_inl}, inlined={ti_delta_inl}, res={ti_val})"
    );

    // Guard-failure + forced low-fuel exact budget verification on combined mixed + two-level workload.
    let guard_src = "
        function leaf(a, b = 1.5) {
            let q = (a + b) * 0.5;
            if (q !== q) return -0;
            return q;
        }
        function mid(x, y, flag) {
            if (!flag) return leaf(x);
            return leaf(x, y) + leaf(y, 2.5);
        }
        function driver(x, y, flag) {
            return mid(x, y, flag);
        }
        let warm = 0;
        for (let k = 0; k < 50; k++) warm = warm + driver(k + 0.5, k & 3, (k & 1) === 0);
        let hits = 0;
        let obj = { valueOf() { hits = hits + 1; return 4.5; } };
        let rObj = driver(1.5, obj, true);
        let rStr = driver('3', 2.5, true);
        let rNaN = driver(NaN, 1.0, false);
        let rNz = 1 / rNaN === -Infinity ? 100 : 0;
        warm + rObj + rStr + rNz + hits;
    ";
    let g_utf16: Vec<u16> = guard_src.encode_utf16().collect();
    let g_probe = compile(&g_utf16).unwrap();
    let g_expected = g_probe.execute_interpreted_value(2_000_000).unwrap();
    let g_jit = compile(&g_utf16).unwrap();
    let mut g_tier = BaselineTier::new(&g_jit);
    let g_actual = g_tier.execute_value(2_000_000).unwrap();
    assert_values_bit_identical("guard_failure_matrix", &g_expected, &g_actual);
    assert!(g_tier.stats().inlined_call_hits >= 10);
    assert!(g_tier.stats().native_call_handoffs >= 2);

    let mut low = 0usize;
    let mut high = 200_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if g_probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 200 && min_budget < 200_000);
    let mut budgets: Vec<usize> = (0..=25).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (25..tail).step_by(89) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile(&g_utf16).unwrap();
        let j_s = compile(&g_utf16).unwrap();
        assert_eq!(
            BaselineTier::new(&j_s).execute_value(budget),
            i_s.execute_interpreted_value(budget),
            "forced low-fuel guard-matrix mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn baseline_paired_hot_kernels_diamond_composition_and_direct_return_matrix() {
    use std::time::Instant;

    // Paired Kernel 1: Checked numeric diamond (16 x 128 = 2,048 iterations).
    let diamond_src = "
        function diamond(a, b, flag) {
            let t;
            if (flag) {
                t = (a + b) * 0.5;
            } else {
                t = (a - b) * 0.25 + 1.5;
            }
            return t + 1;
        }
        function drive(x) {
            for (let i = 0; i < 128; i++) {
                x = diamond(x, i & 7, (i & 1) === 0);
            }
            return x;
        }
        let x = 0.5;
        for (let r = 0; r < 16; r++) x = drive(x);
        x;
    ";
    let d_utf16: Vec<u16> = diamond_src.encode_utf16().collect();
    let d_interp = compile(&d_utf16).unwrap();
    let d_jit = compile(&d_utf16).unwrap();
    let mut d_tier = BaselineTier::new(&d_jit);
    let d_warm = d_interp.execute_interpreted_value(6_000_000).unwrap();
    assert_values_bit_identical(
        "diamond_warm",
        &d_warm,
        &d_tier.execute_value(6_000_000).unwrap(),
    );

    let d_inl_before = d_tier.stats().inlined_call_hits;
    let d_ho_before = d_tier.stats().native_call_handoffs;
    let t0 = Instant::now();
    let d_interp_val = d_interp.execute_interpreted_value(6_000_000).unwrap();
    let d_interp_us = t0.elapsed().as_micros();
    let t1 = Instant::now();
    let d_jit_val = d_tier.execute_value(6_000_000).unwrap();
    let d_jit_us = t1.elapsed().as_micros();
    assert_values_bit_identical("paired_diamond_2048", &d_interp_val, &d_jit_val);
    let d_delta_inl = d_tier.stats().inlined_call_hits - d_inl_before;
    let d_delta_ho = d_tier.stats().native_call_handoffs - d_ho_before;
    assert_eq!(d_delta_inl, 2048);
    assert_eq!(d_delta_ho, 0);

    // Paired Kernel 2: Monomorphic two-call composition f(g(x, i), i) (16 x 64 = 1,024 outer
    // iters = 2,048 composed calls), compared across interpreter, polymorphic direct chain,
    // guarded monomorphic dynamic inlining, and static composition!
    let comp_static_src = "
        function g(a, b) { return (a + b) * 0.5 + 1; }
        function f(x, y) { return x > 20 ? x - y * 0.25 : x + y * 0.5; }
        function run(x) {
            for (let i = 0; i < 64; i++) x = f(g(x, i & 7), i & 3);
            return x;
        }
        let x = 1.5;
        for (let r = 0; r < 16; r++) x = run(x);
        x;
    ";
    let comp_dyn_src = "
        function g(a, b) { return (a + b) * 0.5 + 1; }
        function f(x, y) { return x > 20 ? x - y * 0.25 : x + y * 0.5; }
        function run(f1, g1, x) {
            for (let i = 0; i < 64; i++) x = f1(g1(x, i & 7), i & 3);
            return x;
        }
        let x = 1.5;
        for (let r = 0; r < 16; r++) x = run(f, g, x);
        x;
    ";
    // Both straight-line targets can inline. Keep one equivalent target
    // with a loop so that this case also exercises direct chaining.
    let comp_poly_src = "
        function g0(a, b) { return (a + b) * 0.5 + 1; }
        function g1(a, b) { let x = a + b; for (let i = 0; i < 1; ++i) x *= 0.5; return x + 1; }
        function f0(x, y) { return x > 20 ? x - y * 0.25 : x + y * 0.5; }
        function f1(x, y) { return x > 20 ? x - y * 0.25 : x + y * 0.5; }
        function run(fa, fb, ga, gb, x) {
            for (let i = 0; i < 64; i++) {
                let gf = (i & 1) === 0 ? ga : gb;
                let ff = (i & 1) === 0 ? fa : fb;
                x = ff(gf(x, i & 7), i & 3);
            }
            return x;
        }
        let x = 1.5;
        for (let r = 0; r < 16; r++) x = run(f0, f1, g0, g1, x);
        x;
    ";
    let cs_u: Vec<u16> = comp_static_src.encode_utf16().collect();
    let cd_u: Vec<u16> = comp_dyn_src.encode_utf16().collect();
    let cp_u: Vec<u16> = comp_poly_src.encode_utf16().collect();
    let cs_interp = compile(&cs_u).unwrap();
    let cs_jit = compile(&cs_u).unwrap();
    let cd_jit = compile(&cd_u).unwrap();
    let cp_jit = compile(&cp_u).unwrap();
    let mut cs_tier = BaselineTier::new(&cs_jit);
    let mut cd_tier = BaselineTier::new(&cd_jit);
    let mut cp_tier = BaselineTier::new(&cp_jit);

    let c_warm = cs_interp.execute_interpreted_value(6_000_000).unwrap();
    assert_values_bit_identical(
        "comp_s_warm",
        &c_warm,
        &cs_tier.execute_value(6_000_000).unwrap(),
    );
    assert_values_bit_identical(
        "comp_d_warm",
        &c_warm,
        &cd_tier.execute_value(6_000_000).unwrap(),
    );
    assert_values_bit_identical(
        "comp_p_warm",
        &c_warm,
        &cp_tier.execute_value(6_000_000).unwrap(),
    );
    assert_eq!(
        cd_tier
            .compiled_block(Some(2))
            .expect("dynamic run compiled")
            .guarded_inline_site_count(),
        2
    );

    let cs_inl_b = cs_tier.stats().inlined_call_hits;
    let cd_inl_b = cd_tier.stats().inlined_call_hits;
    let cd_ho_b = cd_tier.stats().native_call_handoffs;
    let cp_ch_b = cp_tier.stats().direct_call_chain_entries;
    let cp_inl_b = cp_tier.stats().inlined_call_hits;
    let cp_ho_b = cp_tier.stats().native_call_handoffs;

    let tc0 = Instant::now();
    let c_iv = cs_interp.execute_interpreted_value(6_000_000).unwrap();
    let c_interp_us = tc0.elapsed().as_micros();
    let tc1 = Instant::now();
    let c_pv = cp_tier.execute_value(6_000_000).unwrap();
    let c_poly_us = tc1.elapsed().as_micros();
    let tc2 = Instant::now();
    let c_dv = cd_tier.execute_value(6_000_000).unwrap();
    let c_dyn_us = tc2.elapsed().as_micros();
    let tc3 = Instant::now();
    let c_sv = cs_tier.execute_value(6_000_000).unwrap();
    let c_static_us = tc3.elapsed().as_micros();

    assert_values_bit_identical("comp_poly", &c_iv, &c_pv);
    assert_values_bit_identical("comp_dyn", &c_iv, &c_dv);
    assert_values_bit_identical("comp_static", &c_iv, &c_sv);
    assert_eq!(cs_tier.stats().inlined_call_hits - cs_inl_b, 2048);
    assert_eq!(cd_tier.stats().inlined_call_hits - cd_inl_b, 2048);
    assert_eq!(cd_tier.stats().native_call_handoffs - cd_ho_b, 0);
    // Handoffs include both chained calls and the first two unlinked
    // targets of this execution. Count each handoff only once.
    let cp_inlined = cp_tier.stats().inlined_call_hits - cp_inl_b;
    let cp_chained = cp_tier.stats().direct_call_chain_entries - cp_ch_b;
    let cp_handoffs = cp_tier.stats().native_call_handoffs - cp_ho_b;
    assert_eq!(cp_inlined + cp_handoffs, 2048);
    assert!(
        cp_chained > 0 && cp_inlined > 0,
        "chained={cp_chained} inlined={cp_inlined} handoffs={cp_handoffs}"
    );
    assert!(cp_chained <= cp_handoffs && cp_handoffs - cp_chained <= 2);

    // Paired Kernel 3: Missing/extra arguments + zero-scratch direct return (16 x 128 = 2,048 iters).
    let direct_src = "
        function id(a) { return a; }
        function defAdd(a, b = 1.25) { return a + b; }
        function drive(x) {
            for (let i = 0; i < 128; i++) {
                x = defAdd(id(x, i, 99));
            }
            return x;
        }
        let x = 0;
        for (let r = 0; r < 16; r++) x = drive(x);
        x;
    ";
    let dr_u: Vec<u16> = direct_src.encode_utf16().collect();
    let dr_interp = compile(&dr_u).unwrap();
    let dr_jit = compile(&dr_u).unwrap();
    let mut dr_tier = BaselineTier::new(&dr_jit);
    let dr_warm = dr_interp.execute_interpreted_value(6_000_000).unwrap();
    assert_values_bit_identical(
        "direct_warm",
        &dr_warm,
        &dr_tier.execute_value(6_000_000).unwrap(),
    );
    let dr_inl_b = dr_tier.stats().inlined_call_hits;
    let dr_ho_b = dr_tier.stats().native_call_handoffs;
    let td0 = Instant::now();
    let dr_iv = dr_interp.execute_interpreted_value(6_000_000).unwrap();
    let dr_interp_us = td0.elapsed().as_micros();
    let td1 = Instant::now();
    let dr_jv = dr_tier.execute_value(6_000_000).unwrap();
    let dr_jit_us = td1.elapsed().as_micros();
    assert_values_bit_identical("paired_direct_2048", &dr_iv, &dr_jv);
    assert_eq!(dr_tier.stats().inlined_call_hits - dr_inl_b, 4096);
    assert_eq!(dr_tier.stats().native_call_handoffs - dr_ho_b, 0);

    eprintln!(
        "TIMING_PAIRED_DIAMOND_2048: interp={d_interp_us}us inlined={d_jit_us}us (handoffs 2048->0, inlined={d_delta_inl}, res={d_jit_val})"
    );
    eprintln!(
        "TIMING_PAIRED_COMP_2048: interp={c_interp_us}us poly_chain={c_poly_us}us dyn_mono_inlined={c_dyn_us}us static_inlined={c_static_us}us (dyn_handoffs 2048->0, res={c_sv})"
    );
    eprintln!(
        "TIMING_PAIRED_DIRECT_2048: interp={dr_interp_us}us inlined={dr_jit_us}us (handoffs 4096->0, inlined=4096, res={dr_jv})"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
fn property_kernel_polymorphism_and_prototype_churn_matches_pinned_native_jsc() {
    let native_jsc = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let body = "
        function hot(o, n) {
            let x = 0;
            for (let i = 0; i < n; i++) x = (x + o.a + i + o.b) & 65535;
            return x;
        }
        let obj = { a: 7, b: 13 };
        let sum = 0;
        for (let r = 0; r < 8; r++) sum += hot(obj, 32);
        delete obj.b;
        sum += hot(obj, 8);
        obj.b = 13;
        sum += hot(obj, 8);
        delete obj.b;
        Object.setPrototypeOf(obj, { b: 99 });
        sum += hot(obj, 8);
        let shapes = [{ a: 1, b: 2 }, { c: 0, a: 3, b: 4 }, { d: 0, a: 5, b: 6 }];
        for (let r = 0; r < 8; r++) {
            for (let s = 0; s < shapes.length; s++) sum += hot(shapes[s], 8);
        }
        __emit('sum', sum);
        sum;
    ";
    let source = format!("{FORMAT_PRELUDE}{body}");
    let utf16: Vec<u16> = source.encode_utf16().collect();

    let interp_script = compile(&utf16).expect("compile interpreter script");
    let mut interp_out = String::new();
    let interp_value = interp_script
        .execute_interpreted_with_output_result(500_000, |args| {
            interp_out.push_str(&format_print_line(args));
            Ok(())
        })
        .expect("interpreter execution");

    let jit_script = compile(&utf16).expect("compile baseline script");
    let mut jit_out = String::new();
    let mut tier = BaselineTier::new(&jit_script);
    let jit_value = tier
        .execute_value_with_output(500_000, |args| {
            jit_out.push_str(&format_print_line(args));
        })
        .expect("baseline execution");
    let stats = tier.stats().clone();
    assert_values_bit_identical("property_kernel", &interp_value, &jit_value);
    assert_eq!(
        jit_out, interp_out,
        "interpreter and Baseline outputs differ"
    );
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.property_cache_fast_hits >= 100, "{stats:?}");

    let output = Command::new(&native_jsc)
        .args(["-e", &source])
        .output()
        .expect("launch native JSC through the bounded wrapper");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native JSC failed: {output:?}"
    );
    let native_out = String::from_utf8(output.stdout).expect("utf-8 native JSC output");
    assert_eq!(
        interp_out, native_out,
        "interpreter diverged from native JSC"
    );
    assert_eq!(jit_out, native_out, "Baseline diverged from native JSC");
}
