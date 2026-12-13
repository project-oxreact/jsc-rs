// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/runtime/MathObject.cpp
//   Source/JavaScriptCore/jit/{JITArithmetic.cpp,AssemblyHelpers.h}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Native `Math` intrinsic lowering for the Baseline tier.
//!
//! Covers unary (`abs`, `sqrt`, `fround`, `floor`, `ceil`, `trunc`, `round`,
//! `sign`, `clz32`), binary (`imul`, `pow`), and variadic scalar (`min`, `max`)
//! `Math` intrinsics, gated by host [`CpuFeatures`] and real builtin identity.
//!
//! Only deterministic IEEE-754 and 32-bit integer operations that map cleanly
//! to x86-64 SSE2/SSE4.1 are lowered here. Everything else (and any guard miss,
//! replacement, proxy, borrowed call, coercion, or unsupported CPU) keeps the
//! existing generic call handoff to the VM.

use crate::compiler::math_builtins::MathMethod;
use crate::values::{PNAN_BITS, ValueBits};

use super::super::x86_64::{BranchSite, Condition, Gpr, LinkError, X86_64Encoder, Xmm};

/// Maximum variadic argument count lowered inline for `Math.min`/`Math.max`.
pub(crate) const MAX_VARIADIC_ARGS: usize = 16;

const ROUNDSD_FLOOR: u8 = 0x09;
const ROUNDSD_CEIL: u8 = 0x0a;
const ROUNDSD_TRUNC: u8 = 0x0b;

/// x86-64 ISA capabilities consulted when selecting native `Math` lowering.
///
/// Exposed so tests can deterministically exercise unsupported-CPU fallback
/// paths (such as disabling SSE4.1 `roundsd`) even on hosts that support them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuFeatures {
    /// SSE4.1 `roundsd` availability for native `floor`/`ceil`/`trunc`/`round`.
    pub sse4_1: bool,
}

impl CpuFeatures {
    /// Detect the current host CPU's supported numeric instruction sets.
    #[must_use]
    pub fn detect() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            Self {
                sse4_1: std::arch::is_x86_feature_detected!("sse4.1"),
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            Self { sse4_1: false }
        }
    }

    /// Baseline x86-64 + SSE2 only (no SSE4.1), for testing CPU fallback paths.
    #[must_use]
    pub const fn baseline_sse2_only() -> Self {
        Self { sse4_1: false }
    }
}

/// A `Math` operation that Baseline can recognize and specialize natively.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum MathIntrinsic {
    Abs = 1,
    Sqrt = 2,
    Fround = 3,
    Floor = 4,
    Ceil = 5,
    Trunc = 6,
    Round = 7,
    Sign = 8,
    Clz32 = 9,
    Imul = 10,
    Min = 11,
    Max = 12,
    Pow = 13,
    Hypot = 14,
}

impl MathIntrinsic {
    /// All specializable `Math` intrinsics in dispatch order.
    pub(crate) const ALL: [Self; 14] = [
        Self::Imul,
        Self::Min,
        Self::Max,
        Self::Pow,
        Self::Hypot,
        Self::Abs,
        Self::Sqrt,
        Self::Floor,
        Self::Ceil,
        Self::Trunc,
        Self::Round,
        Self::Fround,
        Self::Sign,
        Self::Clz32,
    ];

    /// Non-zero 8-bit builtin identity tag carried in bits `32..40` of a
    /// marshaled synthetic JSVALUE64 cell handle for genuine `Math` functions.
    #[must_use]
    pub(crate) const fn tag(self) -> u8 {
        self as u8
    }

    /// Map a compiler-resolved `Math` method to a specializable intrinsic.
    #[must_use]
    pub(crate) const fn from_method(method: MathMethod) -> Option<Self> {
        Some(match method {
            MathMethod::Abs => Self::Abs,
            MathMethod::Sqrt => Self::Sqrt,
            MathMethod::Fround => Self::Fround,
            MathMethod::Floor => Self::Floor,
            MathMethod::Ceil => Self::Ceil,
            MathMethod::Trunc => Self::Trunc,
            MathMethod::Round => Self::Round,
            MathMethod::Sign => Self::Sign,
            MathMethod::Clz32 => Self::Clz32,
            MathMethod::Imul => Self::Imul,
            MathMethod::Min => Self::Min,
            MathMethod::Max => Self::Max,
            MathMethod::Pow => Self::Pow,
            MathMethod::Hypot => Self::Hypot,
            _ => return None,
        })
    }

    /// Maximum table length covering all [`MathIntrinsic::tag`] values (`1..MAX_TAG`).
    pub(crate) const MAX_TAG: usize = 16;

    /// Canonical `Math.<name>` property name corresponding to this intrinsic.
    #[must_use]
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Abs => "abs",
            Self::Sqrt => "sqrt",
            Self::Fround => "fround",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Trunc => "trunc",
            Self::Round => "round",
            Self::Sign => "sign",
            Self::Clz32 => "clz32",
            Self::Imul => "imul",
            Self::Min => "min",
            Self::Max => "max",
            Self::Pow => "pow",
            Self::Hypot => "hypot",
        }
    }

    /// Map a runtime `BuiltinFrame::Math(name)` name to its intrinsic identity.
    #[must_use]
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        crate::compiler::math_builtins::method(name).and_then(Self::from_method)
    }

    /// Number of JavaScript arguments the intrinsic consumes for fixed-arity sites.
    #[must_use]
    pub(crate) const fn arity(self) -> usize {
        match self {
            Self::Abs
            | Self::Sqrt
            | Self::Fround
            | Self::Floor
            | Self::Ceil
            | Self::Trunc
            | Self::Round
            | Self::Sign
            | Self::Clz32 => 1,
            Self::Imul | Self::Pow | Self::Min | Self::Max | Self::Hypot => 2,
        }
    }

    /// Whether this intrinsic supports native lowering at a call site with `argc` arguments.
    #[must_use]
    pub(crate) const fn supports_arity(self, argc: usize) -> bool {
        match self {
            Self::Abs
            | Self::Sqrt
            | Self::Fround
            | Self::Floor
            | Self::Ceil
            | Self::Trunc
            | Self::Round
            | Self::Sign
            | Self::Clz32 => argc == 1,
            Self::Imul | Self::Pow => argc == 2,
            Self::Min | Self::Max => argc <= MAX_VARIADIC_ARGS,
            Self::Hypot => argc <= 3,
        }
    }

    /// Whether `self` emits a native sequence on `features`.
    #[must_use]
    pub(crate) const fn is_emittable(self, features: CpuFeatures) -> bool {
        if self.requires_sse4_1() {
            features.sse4_1
        } else {
            true
        }
    }

    /// Whether `self` requires SSE4.1 `roundsd` for native lowering.
    #[must_use]
    pub(crate) const fn requires_sse4_1(self) -> bool {
        matches!(self, Self::Floor | Self::Ceil | Self::Trunc | Self::Round)
    }

    /// The exact JavaScript result for a unary numeric argument, used as the
    /// portable oracle in tests. Mirrors the compiler's `Math` table.
    #[must_use]
    pub(crate) fn apply(self, value: f64) -> f64 {
        match self {
            Self::Abs => value.abs(),
            Self::Sqrt => value.sqrt(),
            Self::Fround => f64::from(value as f32),
            Self::Floor => value.floor(),
            Self::Ceil => value.ceil(),
            Self::Trunc => value.trunc(),
            Self::Round => crate::numeric::round(value),
            Self::Sign => crate::numeric::sign(value),
            Self::Clz32 => crate::numeric::to_uint32(value).leading_zeros() as f64,
            Self::Min | Self::Max => value,
            Self::Imul => 0.0,
            Self::Pow => f64::NAN,
            Self::Hypot => value.abs(),
        }
    }

    /// Exact portable oracle for binary/variadic scalar intrinsics.
    #[must_use]
    pub(crate) fn apply_slice(self, values: &[f64]) -> f64 {
        match self {
            Self::Min => values
                .iter()
                .copied()
                .fold(f64::INFINITY, crate::numeric::min),
            Self::Max => values
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, crate::numeric::max),
            Self::Imul => {
                let a = crate::numeric::to_int32(values.first().copied().unwrap_or(f64::NAN));
                let b = crate::numeric::to_int32(values.get(1).copied().unwrap_or(f64::NAN));
                a.wrapping_mul(b) as f64
            }
            Self::Pow => crate::numeric::pow(
                values.first().copied().unwrap_or(f64::NAN),
                values.get(1).copied().unwrap_or(f64::NAN),
            ),
            Self::Hypot => match values.len() {
                0 => 0.0,
                1 => values[0].abs(),
                2 => {
                    if values[0].is_infinite() || values[1].is_infinite() {
                        f64::INFINITY
                    } else {
                        values[0].hypot(values[1])
                    }
                }
                3 => {
                    if values.iter().any(|a| a.is_infinite()) {
                        f64::INFINITY
                    } else if values.iter().any(|a| a.is_nan()) {
                        f64::NAN
                    } else {
                        let (ax, ay, az) = (values[0].abs(), values[1].abs(), values[2].abs());
                        let max_abs = ax.max(ay).max(az);
                        if max_abs == 0.0 {
                            0.0
                        } else {
                            let (dx, dy, dz) = (ax / max_abs, ay / max_abs, az / max_abs);
                            max_abs * (dx * dx + dy * dy + dz * dz).sqrt()
                        }
                    }
                }
                _ => f64::NAN,
            },
            _ => self.apply(values.first().copied().unwrap_or(f64::NAN)),
        }
    }
}

/// Emit the x86-64 SSE2/SSE4.1 operation for a unary floating-point `Math` intrinsic.
///
/// `value` holds the unboxed `f64` and receives the result. `s1`, `s2`, `s3`,
/// and `scratch_gpr` are caller-owned temporaries that are dead across the
/// instruction.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_unary_float(
    enc: &mut X86_64Encoder,
    intrinsic: MathIntrinsic,
    value: Xmm,
    s1: Xmm,
    s2: Xmm,
    s3: Xmm,
    scratch_gpr: Gpr,
) -> Result<(), LinkError> {
    match intrinsic {
        MathIntrinsic::Abs => {
            // Clear the sign bit of the low lane: `andpd 0x7fff_ffff_ffff_ffff`.
            enc.movq_i64r(0x7fff_ffff_ffff_ffff, scratch_gpr);
            enc.movq_gpr_xmm(scratch_gpr, s1);
            enc.andpd_rr(s1, value);
        }
        MathIntrinsic::Sqrt => enc.sqrtsd_rr(value, value),
        MathIntrinsic::Fround => {
            enc.cvtsd2ss_rr(value, value);
            enc.cvtss2sd_rr(value, value);
        }
        MathIntrinsic::Floor => enc.roundsd_rri(value, value, ROUNDSD_FLOOR),
        MathIntrinsic::Ceil => enc.roundsd_rri(value, value, ROUNDSD_CEIL),
        MathIntrinsic::Trunc => enc.roundsd_rri(value, value, ROUNDSD_TRUNC),
        MathIntrinsic::Round => {
            // Exact ECMAScript `Math.round(x)` matching `crate::numeric::round`:
            //   upper = ceil(x);
            //   if (upper - 0.5 > x) upper -= 1.0;
            // Preserves `-0.0` for `-0.5`, avoids `x + 0.5` ULP error on
            // `0.5.next_down()`, and passes `NaN` and `±Infinity` unchanged.
            enc.roundsd_rri(value, s1, ROUNDSD_CEIL);
            enc.movsd_rr(s1, s2);
            enc.movq_i64r(0.5_f64.to_bits(), scratch_gpr);
            enc.movq_gpr_xmm(scratch_gpr, s3);
            enc.subsd_rr(s3, s2);
            // `ucomisd s2, value`: `Above` iff `s2 > value` (strictly ordered).
            // `jbe` skips subtraction on `s2 <= value` OR unordered (`NaN`).
            enc.ucomisd_rr(value, s2);
            let keep_upper = enc.jbe_rel32();
            enc.movq_i64r(1.0_f64.to_bits(), scratch_gpr);
            enc.movq_gpr_xmm(scratch_gpr, s3);
            enc.subsd_rr(s3, s1);
            let done = enc.len();
            enc.patch_rel32(keep_upper, done)?;
            enc.movsd_rr(s1, value);
        }
        MathIntrinsic::Sign => {
            // `NaN` -> `NaN`, `±0.0` -> `±0.0`, `> 0` -> `1.0`, `< 0` -> `-1.0`.
            enc.xorpd_rr(s1, s1);
            enc.ucomisd_rr(s1, value);
            let is_nan = enc.jp_rel32();
            let is_zero = enc.je_rel32();
            let is_pos = enc.ja_rel32();
            enc.movq_i64r((-1.0_f64).to_bits(), scratch_gpr);
            enc.movq_gpr_xmm(scratch_gpr, value);
            let done_neg = enc.jmp_rel32();
            let pos_label = enc.len();
            enc.movq_i64r(1.0_f64.to_bits(), scratch_gpr);
            enc.movq_gpr_xmm(scratch_gpr, value);
            let done_label = enc.len();
            enc.patch_rel32(is_nan, done_label)?;
            enc.patch_rel32(is_zero, done_label)?;
            enc.patch_rel32(is_pos, pos_label)?;
            enc.patch_rel32(done_neg, done_label)?;
        }
        _ => unreachable!("handled by specialized lowering"),
    }
    Ok(())
}

/// Convert a boxed JSVALUE64 word in `val_gpr` into exact `ToInt32`/`ToUint32`
/// in the low 32 bits of `out_gpr` for Int32 and finite doubles with `|x| < 2^63`.
/// Any non-number or out-of-range/NaN/Infinity double appends a branch to `fallbacks`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_to_int32_fast(
    enc: &mut X86_64Encoder,
    val_gpr: Gpr,
    out_gpr: Gpr,
    scratch_gpr: Gpr,
    xmm_tmp: Xmm,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    let not_i32 = enc.branch_if_not_int32(val_gpr, number_tag);
    enc.movl_rr(val_gpr, out_gpr);
    let done = enc.jmp_rel32();

    let double_path = enc.len();
    enc.patch_rel32(not_i32, double_path)?;
    fallbacks.push(enc.branch_if_not_number(val_gpr, number_tag));
    enc.unbox_double(val_gpr, scratch_gpr, xmm_tmp, number_tag);
    enc.cvttsd2si_rr64(xmm_tmp, out_gpr);
    // `cvttsd2si` returns `0x8000_0000_0000_0000` for `NaN`, `±Infinity`, and
    // `|x| >= 2^63` (where `2^63 <= |x| < 2^84` can still have non-zero low 32 bits).
    enc.movq_i64r(0x8000_0000_0000_0000, scratch_gpr);
    enc.cmpq_rr(scratch_gpr, out_gpr);
    fallbacks.push(enc.je_rel32());

    let done_label = enc.len();
    enc.patch_rel32(done, done_label)?;
    Ok(())
}

/// Emit native `Math.clz32(x)` from a boxed JSVALUE64 argument in `arg_gpr`,
/// leaving the boxed Int32 result (`0..=32`) in `dst_gpr`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_clz32(
    enc: &mut X86_64Encoder,
    arg_gpr: Gpr,
    dst_gpr: Gpr,
    scratch_gpr: Gpr,
    xmm_tmp: Xmm,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    emit_to_int32_fast(
        enc,
        arg_gpr,
        dst_gpr,
        scratch_gpr,
        xmm_tmp,
        number_tag,
        fallbacks,
    )?;
    enc.testl_rr(dst_gpr, dst_gpr);
    let non_zero = enc.jne_rel32();
    enc.movl_i32r(32, dst_gpr);
    let done_zero = enc.jmp_rel32();
    let non_zero_label = enc.len();
    enc.bsrl_rr(dst_gpr, dst_gpr);
    enc.xorl_ir(31, dst_gpr);
    let done_label = enc.len();
    enc.patch_rel32(non_zero, non_zero_label)?;
    enc.patch_rel32(done_zero, done_label)?;
    enc.box_int32(dst_gpr, dst_gpr, number_tag);
    Ok(())
}

/// Emit native `Math.imul(a, b)` from boxed JSVALUE64 arguments in `lhs_gpr`
/// and `rhs_gpr`, leaving the boxed Int32 product in `dst_gpr`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_imul(
    enc: &mut X86_64Encoder,
    lhs_gpr: Gpr,
    rhs_gpr: Gpr,
    dst_gpr: Gpr,
    lhs_i32_gpr: Gpr,
    scratch_gpr: Gpr,
    xmm_tmp: Xmm,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    emit_to_int32_fast(
        enc,
        lhs_gpr,
        lhs_i32_gpr,
        scratch_gpr,
        xmm_tmp,
        number_tag,
        fallbacks,
    )?;
    emit_to_int32_fast(
        enc,
        rhs_gpr,
        dst_gpr,
        scratch_gpr,
        xmm_tmp,
        number_tag,
        fallbacks,
    )?;
    enc.imull_rr(lhs_i32_gpr, dst_gpr);
    enc.box_int32(dst_gpr, dst_gpr, number_tag);
    Ok(())
}

/// Combine `acc` and `rhs` with exact ECMAScript `Math.min` (`is_min == true`)
/// or `Math.max` (`is_min == false`) semantics, preserving `NaN`, `-0.0`, `+0.0`,
/// and `±Infinity`.
pub(crate) fn emit_min_max_step(
    enc: &mut X86_64Encoder,
    is_min: bool,
    acc: Xmm,
    rhs: Xmm,
    scratch_gpr: Gpr,
) -> Result<(), LinkError> {
    enc.ucomisd_rr(rhs, acc);
    let is_nan = enc.jp_rel32();
    let is_eq = enc.je_rel32();
    let keep_acc = if is_min {
        enc.jb_rel32()
    } else {
        enc.ja_rel32()
    };
    enc.movsd_rr(rhs, acc);
    let done_take = enc.jmp_rel32();

    // Equal values (including `+0.0` vs `-0.0`): bitwise OR chooses `-0.0` for
    // `Math.min`, bitwise AND chooses `+0.0` for `Math.max`.
    let eq_label = enc.len();
    if is_min {
        enc.orpd_rr(rhs, acc);
    } else {
        enc.andpd_rr(rhs, acc);
    }
    let done_eq = enc.jmp_rel32();

    // Unordered: at least one operand is NaN.
    let nan_label = enc.len();
    enc.movq_i64r(PNAN_BITS, scratch_gpr);
    enc.movq_gpr_xmm(scratch_gpr, acc);

    let done_label = enc.len();
    enc.patch_rel32(is_nan, nan_label)?;
    enc.patch_rel32(is_eq, eq_label)?;
    enc.patch_rel32(keep_acc, done_label)?;
    enc.patch_rel32(done_take, done_label)?;
    enc.patch_rel32(done_eq, done_label)?;
    Ok(())
}

/// Emit `Math.min()` (`+Infinity`) or `Math.max()` (`-Infinity`) into `dst_gpr`.
pub(crate) fn emit_min_max_zero_args(enc: &mut X86_64Encoder, is_min: bool, dst_gpr: Gpr) {
    let value = if is_min {
        f64::INFINITY
    } else {
        f64::NEG_INFINITY
    };
    enc.movq_i64r(ValueBits::from_number_purified(value).raw(), dst_gpr);
}

/// Emit fast-path 2-argument `Math.min(a, b)` / `Math.max(a, b)` with a
/// branchless Int32 fast path and exact SSE2 double fallback.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_min_max_2_fast(
    enc: &mut X86_64Encoder,
    is_min: bool,
    lhs_gpr: Gpr,
    rhs_gpr: Gpr,
    dst_gpr: Gpr,
    scratch_gpr: Gpr,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    let lhs_not_i32 = enc.branch_if_not_int32(lhs_gpr, number_tag);
    let rhs_not_i32 = enc.branch_if_not_int32(rhs_gpr, number_tag);
    // Both operands are strict Int32 (no NaN, no -0.0).
    enc.cmpl_rr(rhs_gpr, lhs_gpr);
    let pick_rhs = if is_min {
        Condition::Greater
    } else {
        Condition::Less
    };
    enc.cmovcc32_rr(pick_rhs, rhs_gpr, lhs_gpr);
    enc.box_int32(lhs_gpr, dst_gpr, number_tag);
    let done_i32 = enc.jmp_rel32();

    let double_label = enc.len();
    enc.patch_rel32(lhs_not_i32, double_label)?;
    enc.patch_rel32(rhs_not_i32, double_label)?;
    fallbacks.push(enc.extract_number_to_xmm(lhs_gpr, scratch_gpr, Xmm::Xmm0, number_tag)?);
    fallbacks.push(enc.extract_number_to_xmm(rhs_gpr, scratch_gpr, Xmm::Xmm1, number_tag)?);
    emit_min_max_step(enc, is_min, Xmm::Xmm0, Xmm::Xmm1, scratch_gpr)?;
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;

    let done_label = enc.len();
    enc.patch_rel32(done_i32, done_label)?;
    Ok(())
}

/// Emit native `Math.pow(base, exp)` matching `crate::numeric::pow` bit-for-bit
/// for Int32 exponents in `0..=1000` and double exponents `-0.0`, `+0.5`, `-0.5`.
/// General exponents (`-1`, `-2`, `2.5`, `NaN`, `±Infinity`, `> 1000`) and non-numbers
/// jump cleanly to `fallbacks` so negative exponents stay bit-exact with libm `pow`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_pow(
    enc: &mut X86_64Encoder,
    base_gpr: Gpr,
    exp_gpr: Gpr,
    dst_gpr: Gpr,
    exp_bits_gpr: Gpr,
    scratch_gpr: Gpr,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    // Validate and unbox `base` into `Xmm0` first.
    fallbacks.push(enc.extract_number_to_xmm(base_gpr, scratch_gpr, Xmm::Xmm0, number_tag)?);

    let exp_not_i32 = enc.branch_if_not_int32(exp_gpr, number_tag);
    // Int32 exponent fast path (`0..=1000`). Unsigned compare rejects `< 0` and `> 1000`.
    enc.movl_rr(exp_gpr, exp_bits_gpr);
    enc.cmpl_ir(1000, exp_bits_gpr);
    fallbacks.push(enc.ja_rel32());
    // Binary squaring loop matching `crate::numeric::pow` exactly.
    enc.movq_i64r(1.0_f64.to_bits(), scratch_gpr);
    enc.movq_gpr_xmm(scratch_gpr, Xmm::Xmm1);
    let loop_head = enc.len();
    enc.testl_rr(exp_bits_gpr, exp_bits_gpr);
    let loop_done_0 = enc.je_rel32();
    enc.movl_rr(exp_bits_gpr, scratch_gpr);
    enc.andl_ir(1, scratch_gpr);
    let skip_mul = enc.je_rel32();
    enc.mulsd_rr(Xmm::Xmm0, Xmm::Xmm1);
    let after_mul = enc.len();
    enc.patch_rel32(skip_mul, after_mul)?;
    enc.shrl_i8r(1, exp_bits_gpr);
    let loop_done_1 = enc.je_rel32();
    enc.mulsd_rr(Xmm::Xmm0, Xmm::Xmm0);
    let loop_back = enc.jmp_rel32();
    enc.patch_rel32(loop_back, loop_head)?;
    let loop_exit = enc.len();
    enc.patch_rel32(loop_done_0, loop_exit)?;
    enc.patch_rel32(loop_done_1, loop_exit)?;
    enc.movsd_rr(Xmm::Xmm1, Xmm::Xmm0);
    let done_i32_pow = enc.jmp_rel32();

    // Double exponent path (`-0.0`, `+0.5`, `-0.5`).
    let double_exp_label = enc.len();
    enc.patch_rel32(exp_not_i32, double_exp_label)?;
    fallbacks.push(enc.branch_if_not_number(exp_gpr, number_tag));
    enc.unbox_double(exp_gpr, scratch_gpr, Xmm::Xmm1, number_tag);
    enc.movq_xmm_gpr(Xmm::Xmm1, exp_bits_gpr);

    // `exp == -0.0` -> `1.0` even for `base = NaN` or `±Infinity`.
    enc.movq_i64r((-0.0_f64).to_bits(), scratch_gpr);
    enc.cmpq_rr(scratch_gpr, exp_bits_gpr);
    let not_neg_zero = enc.jne_rel32();
    enc.movq_i64r(1.0_f64.to_bits(), scratch_gpr);
    enc.movq_gpr_xmm(scratch_gpr, Xmm::Xmm0);
    let done_neg_zero = enc.jmp_rel32();

    let check_half = enc.len();
    enc.patch_rel32(not_neg_zero, check_half)?;
    enc.movq_i64r(0.5_f64.to_bits(), scratch_gpr);
    enc.cmpq_rr(scratch_gpr, exp_bits_gpr);
    let is_pos_half = enc.je_rel32();
    enc.movq_i64r((-0.5_f64).to_bits(), scratch_gpr);
    enc.cmpq_rr(scratch_gpr, exp_bits_gpr);
    fallbacks.push(enc.jne_rel32());

    // `exp` is `+0.5` or `-0.5`: sign bit in `exp_bits_gpr` distinguishes them.
    let half_label = enc.len();
    enc.patch_rel32(is_pos_half, half_label)?;
    // `Xmm1 = abs(base)`
    enc.movq_i64r(0x7fff_ffff_ffff_ffff, scratch_gpr);
    enc.movq_gpr_xmm(scratch_gpr, Xmm::Xmm2);
    enc.movsd_rr(Xmm::Xmm0, Xmm::Xmm1);
    enc.andpd_rr(Xmm::Xmm2, Xmm::Xmm1);
    // If `base == ±0.0` or `base == ±Infinity`, `root = abs(base)` (handles
    // `pow(-0.0, 0.5) == +0.0` and `pow(-Infinity, 0.5) == +Infinity`).
    enc.movq_xmm_gpr(Xmm::Xmm1, scratch_gpr);
    enc.testq_rr(scratch_gpr, scratch_gpr);
    let root_is_abs_0 = enc.je_rel32();
    enc.movq_i64r(f64::INFINITY.to_bits(), dst_gpr);
    enc.cmpq_rr(dst_gpr, scratch_gpr);
    let root_is_abs_inf = enc.je_rel32();
    enc.sqrtsd_rr(Xmm::Xmm0, Xmm::Xmm1);

    let root_ready = enc.len();
    enc.patch_rel32(root_is_abs_0, root_ready)?;
    enc.patch_rel32(root_is_abs_inf, root_ready)?;
    // If `exp == -0.5` (sign bit set), take reciprocal `1.0 / root`.
    enc.testq_rr(exp_bits_gpr, exp_bits_gpr);
    let skip_recip = enc.jns_rel32();
    enc.movq_i64r(1.0_f64.to_bits(), scratch_gpr);
    enc.movq_gpr_xmm(scratch_gpr, Xmm::Xmm2);
    enc.divsd_rr(Xmm::Xmm1, Xmm::Xmm2);
    enc.movsd_rr(Xmm::Xmm2, Xmm::Xmm1);
    let after_recip = enc.len();
    enc.patch_rel32(skip_recip, after_recip)?;
    enc.movsd_rr(Xmm::Xmm1, Xmm::Xmm0);

    let box_label = enc.len();
    enc.patch_rel32(done_i32_pow, box_label)?;
    enc.patch_rel32(done_neg_zero, box_label)?;
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;
    Ok(())
}

/// Small constant exponents for zero-loop, bit-exact `Math.pow(base, c)` specialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConstPowExp {
    Zero,
    One,
    Two,
    Three,
    Half,
    NegHalf,
}

impl ConstPowExp {
    /// Classify a constant numeric `ValueBits` into a specialized constant exponent,
    /// returning `(kind, expected_raw_bits)` so generated code can still verify the
    /// exact runtime JSVALUE64 word before taking the specialized body.
    #[must_use]
    pub(crate) fn from_bits(bits: ValueBits) -> Option<(Self, u64)> {
        if let Some(i) = bits.as_i32() {
            let kind = match i {
                0 => Self::Zero,
                1 => Self::One,
                2 => Self::Two,
                3 => Self::Three,
                _ => return None,
            };
            return Some((kind, bits.raw()));
        }
        let d = bits.as_number()?;
        if d == 0.0 {
            Some((Self::Zero, bits.raw()))
        } else if d == 0.5 {
            Some((Self::Half, bits.raw()))
        } else if d == -0.5 {
            Some((Self::NegHalf, bits.raw()))
        } else {
            None
        }
    }
}

/// Emit a guarded, zero-loop `Math.pow(base, exp)` specialized for a known constant
/// exponent (`0`, `-0`, `1`, `2`, `3`, `-1`, `0.5`, `-0.5`).
///
/// Still verifies `exp_gpr == expected_bits` in two instructions so stale hints are
/// unconditionally sound, falling back to `fallbacks` on any mismatch or non-number.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_pow_const(
    enc: &mut X86_64Encoder,
    kind: ConstPowExp,
    expected_exp_bits: u64,
    base_gpr: Gpr,
    exp_gpr: Gpr,
    dst_gpr: Gpr,
    scratch_gpr: Gpr,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    enc.movq_i64r(expected_exp_bits, scratch_gpr);
    enc.cmpq_rr(scratch_gpr, exp_gpr);
    fallbacks.push(enc.jne_rel32());

    match kind {
        ConstPowExp::Zero => {
            // `Math.pow(x, ±0) === 1` for every JS number (including NaN and ±Infinity).
            fallbacks.push(enc.branch_if_not_number(base_gpr, number_tag));
            enc.movl_i32r(1, dst_gpr);
            enc.box_int32(dst_gpr, dst_gpr, number_tag);
        }
        ConstPowExp::One => {
            // `Math.pow(x, 1) === x` with NaN purified and `-0.0` / `±Infinity` preserved.
            let not_i32 = enc.branch_if_not_int32(base_gpr, number_tag);
            enc.movq_rr(base_gpr, dst_gpr);
            let done = enc.jmp_rel32();
            let double_label = enc.len();
            enc.patch_rel32(not_i32, double_label)?;
            fallbacks.push(enc.branch_if_not_number(base_gpr, number_tag));
            enc.unbox_double(base_gpr, scratch_gpr, Xmm::Xmm0, number_tag);
            enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;
            let done_label = enc.len();
            enc.patch_rel32(done, done_label)?;
        }
        ConstPowExp::Two => {
            // Int32 fast path (`|x| <= 46340` never overflows i32 and is never -0.0);
            // overflow or double falls to exact `mulsd(x, x)`.
            let not_i32 = enc.branch_if_not_int32(base_gpr, number_tag);
            enc.movl_rr(base_gpr, dst_gpr);
            enc.imull_rr(dst_gpr, dst_gpr);
            let overflow = enc.jo_rel32();
            enc.box_int32(dst_gpr, dst_gpr, number_tag);
            let done = enc.jmp_rel32();

            let double_label = enc.len();
            enc.patch_rel32(not_i32, double_label)?;
            enc.patch_rel32(overflow, double_label)?;
            fallbacks.push(enc.extract_number_to_xmm(
                base_gpr,
                scratch_gpr,
                Xmm::Xmm0,
                number_tag,
            )?);
            enc.mulsd_rr(Xmm::Xmm0, Xmm::Xmm0);
            enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;
            let done_label = enc.len();
            enc.patch_rel32(done, done_label)?;
        }
        ConstPowExp::Three => {
            fallbacks.push(enc.extract_number_to_xmm(
                base_gpr,
                scratch_gpr,
                Xmm::Xmm0,
                number_tag,
            )?);
            enc.movsd_rr(Xmm::Xmm0, Xmm::Xmm1);
            enc.mulsd_rr(Xmm::Xmm0, Xmm::Xmm0);
            enc.mulsd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;
        }
        ConstPowExp::Half | ConstPowExp::NegHalf => {
            fallbacks.push(enc.extract_number_to_xmm(
                base_gpr,
                scratch_gpr,
                Xmm::Xmm0,
                number_tag,
            )?);
            // `Xmm1 = abs(base)` so `±0.0` and `±Infinity` preserve ECMA-262 rules
            // (`pow(-0.0, 0.5) === +0.0`, `pow(-Infinity, 0.5) === +Infinity`).
            enc.movq_i64r(0x7fff_ffff_ffff_ffff, scratch_gpr);
            enc.movq_gpr_xmm(scratch_gpr, Xmm::Xmm2);
            enc.movsd_rr(Xmm::Xmm0, Xmm::Xmm1);
            enc.andpd_rr(Xmm::Xmm2, Xmm::Xmm1);
            enc.movq_xmm_gpr(Xmm::Xmm1, scratch_gpr);
            enc.testq_rr(scratch_gpr, scratch_gpr);
            let root_is_abs_0 = enc.je_rel32();
            enc.movq_i64r(f64::INFINITY.to_bits(), dst_gpr);
            enc.cmpq_rr(dst_gpr, scratch_gpr);
            let root_is_abs_inf = enc.je_rel32();
            enc.sqrtsd_rr(Xmm::Xmm0, Xmm::Xmm1);
            let root_ready = enc.len();
            enc.patch_rel32(root_is_abs_0, root_ready)?;
            enc.patch_rel32(root_is_abs_inf, root_ready)?;
            if kind == ConstPowExp::NegHalf {
                enc.movq_i64r(1.0_f64.to_bits(), scratch_gpr);
                enc.movq_gpr_xmm(scratch_gpr, Xmm::Xmm2);
                enc.divsd_rr(Xmm::Xmm1, Xmm::Xmm2);
                enc.movsd_rr(Xmm::Xmm2, Xmm::Xmm1);
            }
            enc.box_number_purified(Xmm::Xmm1, Xmm::Xmm0, dst_gpr, scratch_gpr, number_tag)?;
        }
    }
    Ok(())
}

/// Emit exact `Math.hypot()` -> `+0.0` (Int32 `0`).
pub(crate) fn emit_hypot_0(enc: &mut X86_64Encoder, dst_gpr: Gpr, number_tag: Gpr) {
    enc.movq_rr(number_tag, dst_gpr);
}

/// Emit exact `Math.hypot(x)` -> `Math.abs(x)` (including `-0.0 -> +0.0`, `±Inf -> +Inf`, `NaN`).
pub(crate) fn emit_hypot_1(
    enc: &mut X86_64Encoder,
    arg_gpr: Gpr,
    dst_gpr: Gpr,
    scratch_gpr: Gpr,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    fallbacks.push(enc.extract_number_to_xmm(arg_gpr, scratch_gpr, Xmm::Xmm0, number_tag)?);
    emit_unary_float(
        enc,
        MathIntrinsic::Abs,
        Xmm::Xmm0,
        Xmm::Xmm1,
        Xmm::Xmm2,
        Xmm::Xmm3,
        scratch_gpr,
    )?;
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;
    Ok(())
}

/// Emit bit-exact `Math.hypot(a, b)`:
/// - Both `Int32` with `a^2 + b^2 <= 2^53`: exact 64-bit integer sum of squares +
///   correctly-rounded IEEE-754 `sqrtsd` (0 ULP guaranteed vs `libm hypot`).
/// - Either operand `±Infinity`: `+Infinity` (takes precedence over `NaN`).
/// - Either operand `NaN`: canonical `NaN`.
/// - Either operand `±0.0`: exact `|other|` (preserving subnormals and `f64::MAX`).
/// - General non-zero doubles or huge Int32 sums `> 2^53`: clean fallback to `libm hypot`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_hypot_2(
    enc: &mut X86_64Encoder,
    lhs_gpr: Gpr,
    rhs_gpr: Gpr,
    dst_gpr: Gpr,
    tmp_gpr: Gpr,
    scratch_gpr: Gpr,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    let lhs_not_i32 = enc.branch_if_not_int32(lhs_gpr, number_tag);
    let rhs_not_i32 = enc.branch_if_not_int32(rhs_gpr, number_tag);

    // Exact 64-bit integer `a^2 + b^2` (max `2 * 2^62 = 2^63`, cannot overflow u64).
    enc.movslq_rr(lhs_gpr, dst_gpr);
    enc.imulq_rr(dst_gpr, dst_gpr);
    enc.movslq_rr(rhs_gpr, tmp_gpr);
    enc.imulq_rr(tmp_gpr, tmp_gpr);
    enc.addq_rr(tmp_gpr, dst_gpr);
    // Exact `f64` conversion requires `a^2 + b^2 <= 2^53`.
    enc.movq_i64r(1_u64 << 53, scratch_gpr);
    enc.cmpq_rr(scratch_gpr, dst_gpr);
    fallbacks.push(enc.ja_rel32());
    enc.cvtsi2sd_rr64(dst_gpr, Xmm::Xmm0);
    enc.sqrtsd_rr(Xmm::Xmm0, Xmm::Xmm0);
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;
    let done_i32 = enc.jmp_rel32();

    // Double/mixed special-case exact path: ±Infinity, NaN, and ±0.0.
    let double_label = enc.len();
    enc.patch_rel32(lhs_not_i32, double_label)?;
    enc.patch_rel32(rhs_not_i32, double_label)?;
    fallbacks.push(enc.extract_number_to_xmm(lhs_gpr, scratch_gpr, Xmm::Xmm0, number_tag)?);
    fallbacks.push(enc.extract_number_to_xmm(rhs_gpr, scratch_gpr, Xmm::Xmm1, number_tag)?);

    // Clear sign bits into `dst_gpr = |a|_bits` and `tmp_gpr = |b|_bits`.
    enc.movq_i64r(0x7fff_ffff_ffff_ffff, scratch_gpr);
    enc.movq_gpr_xmm(scratch_gpr, Xmm::Xmm2);
    enc.andpd_rr(Xmm::Xmm2, Xmm::Xmm0);
    enc.andpd_rr(Xmm::Xmm2, Xmm::Xmm1);
    enc.movq_xmm_gpr(Xmm::Xmm0, dst_gpr);
    enc.movq_xmm_gpr(Xmm::Xmm1, tmp_gpr);

    // Infinity dominates NaN per ECMA-262.
    enc.movq_i64r(f64::INFINITY.to_bits(), scratch_gpr);
    enc.cmpq_rr(scratch_gpr, dst_gpr);
    let inf_1 = enc.je_rel32();
    enc.cmpq_rr(scratch_gpr, tmp_gpr);
    let inf_2 = enc.je_rel32();

    // NaN check (`|x|_bits > INF_BITS`).
    enc.cmpq_rr(scratch_gpr, dst_gpr);
    let nan_1 = enc.ja_rel32();
    enc.cmpq_rr(scratch_gpr, tmp_gpr);
    let nan_2 = enc.ja_rel32();

    // Zero check: if `|a| == 0`, return `|b|`; if `|b| == 0`, return `|a|`.
    enc.testq_rr(dst_gpr, dst_gpr);
    let a_is_zero = enc.je_rel32();
    enc.testq_rr(tmp_gpr, tmp_gpr);
    let b_is_zero = enc.je_rel32();
    // Both finite non-zero with at least one double -> delegate to libm `hypot`.
    fallbacks.push(enc.jmp_rel32());

    let a_zero_label = enc.len();
    enc.patch_rel32(a_is_zero, a_zero_label)?;
    enc.movq_rr(tmp_gpr, dst_gpr);
    let box_abs_label = enc.len();
    enc.patch_rel32(b_is_zero, box_abs_label)?;
    enc.movq_gpr_xmm(dst_gpr, Xmm::Xmm0);
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;
    let done_zero = enc.jmp_rel32();

    let inf_label = enc.len();
    enc.patch_rel32(inf_1, inf_label)?;
    enc.patch_rel32(inf_2, inf_label)?;
    enc.movq_i64r(
        ValueBits::from_number_purified(f64::INFINITY).raw(),
        dst_gpr,
    );
    let done_inf = enc.jmp_rel32();

    let nan_label = enc.len();
    enc.patch_rel32(nan_1, nan_label)?;
    enc.patch_rel32(nan_2, nan_label)?;
    enc.movq_i64r(ValueBits::nan().raw(), dst_gpr);

    let done_label = enc.len();
    enc.patch_rel32(done_i32, done_label)?;
    enc.patch_rel32(done_zero, done_label)?;
    enc.patch_rel32(done_inf, done_label)?;
    Ok(())
}

/// Emit bit-exact 3-argument `Math.hypot(a, b, c)` matching `math_builtins::hypot`
/// and pinned JSC's `std::hypot(a, b, c)`: scales all three terms by `max(|a|, |b|, |c|)`
/// to prevent overflow and underflow while preserving `Infinity > NaN` precedence and `+0.0`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_hypot_3(
    enc: &mut X86_64Encoder,
    a_gpr: Gpr,
    b_gpr: Gpr,
    c_gpr: Gpr,
    dst_gpr: Gpr,
    scratch_gpr: Gpr,
    number_tag: Gpr,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), LinkError> {
    fallbacks.push(enc.extract_number_to_xmm(a_gpr, scratch_gpr, Xmm::Xmm0, number_tag)?);
    fallbacks.push(enc.extract_number_to_xmm(b_gpr, scratch_gpr, Xmm::Xmm1, number_tag)?);
    fallbacks.push(enc.extract_number_to_xmm(c_gpr, scratch_gpr, Xmm::Xmm2, number_tag)?);

    // Clear sign bits on all three values (`Xmm0 = |a|`, `Xmm1 = |b|`, `Xmm2 = |c|`).
    enc.movq_i64r(0x7fff_ffff_ffff_ffff, scratch_gpr);
    enc.movq_gpr_xmm(scratch_gpr, Xmm::Xmm3);
    enc.andpd_rr(Xmm::Xmm3, Xmm::Xmm0);
    enc.andpd_rr(Xmm::Xmm3, Xmm::Xmm1);
    enc.andpd_rr(Xmm::Xmm3, Xmm::Xmm2);

    // Extract absolute bits: check ALL three for ±Infinity BEFORE checking NaN,
    // because ECMA-262 requires `Math.hypot(NaN, Infinity, 1) === +Infinity`.
    enc.movq_i64r(f64::INFINITY.to_bits(), scratch_gpr);
    let mut inf_jumps = Vec::with_capacity(3);
    for xmm in [Xmm::Xmm0, Xmm::Xmm1, Xmm::Xmm2] {
        enc.movq_xmm_gpr(xmm, dst_gpr);
        enc.cmpq_rr(scratch_gpr, dst_gpr);
        inf_jumps.push(enc.je_rel32());
    }
    let mut nan_jumps = Vec::with_capacity(3);
    for xmm in [Xmm::Xmm0, Xmm::Xmm1, Xmm::Xmm2] {
        enc.movq_xmm_gpr(xmm, dst_gpr);
        enc.cmpq_rr(scratch_gpr, dst_gpr);
        nan_jumps.push(enc.ja_rel32());
    }

    // All three are finite non-negative: compute `Xmm3 = max(Xmm0, Xmm1, Xmm2)`.
    enc.movsd_rr(Xmm::Xmm0, Xmm::Xmm3);
    enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm3);
    let keep_0 = enc.jae_rel32();
    enc.movsd_rr(Xmm::Xmm1, Xmm::Xmm3);
    let after_1 = enc.len();
    enc.patch_rel32(keep_0, after_1)?;
    enc.ucomisd_rr(Xmm::Xmm2, Xmm::Xmm3);
    let keep_01 = enc.jae_rel32();
    enc.movsd_rr(Xmm::Xmm2, Xmm::Xmm3);
    let after_2 = enc.len();
    enc.patch_rel32(keep_01, after_2)?;

    // If `max_abs == 0.0`, return `+0.0` (Int32 `0`).
    enc.movq_xmm_gpr(Xmm::Xmm3, dst_gpr);
    enc.testq_rr(dst_gpr, dst_gpr);
    let all_zero = enc.je_rel32();

    // `max_abs * (((ax / max_abs)^2 + (ay / max_abs)^2) + (az / max_abs)^2).sqrt()`
    enc.divsd_rr(Xmm::Xmm3, Xmm::Xmm0);
    enc.mulsd_rr(Xmm::Xmm0, Xmm::Xmm0);
    enc.divsd_rr(Xmm::Xmm3, Xmm::Xmm1);
    enc.mulsd_rr(Xmm::Xmm1, Xmm::Xmm1);
    enc.addsd_rr(Xmm::Xmm1, Xmm::Xmm0);
    enc.divsd_rr(Xmm::Xmm3, Xmm::Xmm2);
    enc.mulsd_rr(Xmm::Xmm2, Xmm::Xmm2);
    enc.addsd_rr(Xmm::Xmm2, Xmm::Xmm0);
    enc.sqrtsd_rr(Xmm::Xmm0, Xmm::Xmm0);
    enc.mulsd_rr(Xmm::Xmm3, Xmm::Xmm0);
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, dst_gpr, scratch_gpr, number_tag)?;
    let done_scaled = enc.jmp_rel32();

    let zero_label = enc.len();
    enc.patch_rel32(all_zero, zero_label)?;
    enc.movq_rr(number_tag, dst_gpr);
    let done_zero = enc.jmp_rel32();

    let inf_label = enc.len();
    for j in inf_jumps {
        enc.patch_rel32(j, inf_label)?;
    }
    enc.movq_i64r(
        ValueBits::from_number_purified(f64::INFINITY).raw(),
        dst_gpr,
    );
    let done_inf = enc.jmp_rel32();

    let nan_label = enc.len();
    for j in nan_jumps {
        enc.patch_rel32(j, nan_label)?;
    }
    enc.movq_i64r(ValueBits::nan().raw(), dst_gpr);

    let done_label = enc.len();
    enc.patch_rel32(done_scaled, done_label)?;
    enc.patch_rel32(done_zero, done_label)?;
    enc.patch_rel32(done_inf, done_label)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_inlineable_math_methods_and_tags() {
        assert_eq!(
            MathIntrinsic::from_method(MathMethod::Sqrt),
            Some(MathIntrinsic::Sqrt)
        );
        assert_eq!(
            MathIntrinsic::from_method(MathMethod::Abs),
            Some(MathIntrinsic::Abs)
        );
        assert_eq!(
            MathIntrinsic::from_method(MathMethod::Pow),
            Some(MathIntrinsic::Pow)
        );
        assert_eq!(
            MathIntrinsic::from_method(MathMethod::Min),
            Some(MathIntrinsic::Min)
        );
        assert_eq!(
            MathIntrinsic::from_method(MathMethod::Imul),
            Some(MathIntrinsic::Imul)
        );
        assert_eq!(
            MathIntrinsic::from_name("clz32"),
            Some(MathIntrinsic::Clz32)
        );
        assert_eq!(MathIntrinsic::from_method(MathMethod::Sin), None);
        assert!(MathIntrinsic::Sqrt.is_emittable(CpuFeatures::baseline_sse2_only()));
        assert!(MathIntrinsic::Floor.requires_sse4_1());
        assert!(!MathIntrinsic::Imul.requires_sse4_1());
        assert_ne!(MathIntrinsic::Abs.tag(), 0);
        assert_ne!(MathIntrinsic::Min.tag(), MathIntrinsic::Max.tag());
    }

    #[test]
    fn reference_results_match_javascript_edges() {
        assert_eq!(MathIntrinsic::Abs.apply(-0.0).to_bits(), 0.0_f64.to_bits());
        assert!(MathIntrinsic::Sqrt.apply(-0.0).is_sign_negative());
        assert!(MathIntrinsic::Sqrt.apply(-1.0).is_nan());
        assert_eq!(MathIntrinsic::Sqrt.apply(9.0), 3.0);
        assert_eq!(MathIntrinsic::Fround.apply(1.1), f64::from(1.1_f32));
        assert!(MathIntrinsic::Fround.apply(-0.0).is_sign_negative());
        assert_eq!(MathIntrinsic::Floor.apply(-0.5), -1.0);
        assert_eq!(MathIntrinsic::Ceil.apply(0.5), 1.0);
        assert_eq!(MathIntrinsic::Trunc.apply(-1.9), -1.0);
        assert!(MathIntrinsic::Round.apply(-0.5).is_sign_negative());
        assert!(MathIntrinsic::Sign.apply(-0.0).is_sign_negative());
        assert_eq!(MathIntrinsic::Sign.apply(-3.0), -1.0);
        assert_eq!(MathIntrinsic::Clz32.apply(0.0), 32.0);
        assert_eq!(MathIntrinsic::Clz32.apply(1.0), 31.0);
        assert_eq!(
            MathIntrinsic::Imul.apply_slice(&[0xffff_ffff_u32 as f64, 5.0]),
            -5.0
        );
        assert!(
            MathIntrinsic::Min
                .apply_slice(&[0.0, -0.0])
                .is_sign_negative()
        );
        assert!(
            MathIntrinsic::Max
                .apply_slice(&[-0.0, 0.0])
                .is_sign_positive()
        );
        assert_eq!(
            MathIntrinsic::Pow.apply_slice(&[-0.0, 0.5]).to_bits(),
            0.0_f64.to_bits()
        );
        assert_eq!(
            MathIntrinsic::Pow.apply_slice(&[f64::NEG_INFINITY, 0.5]),
            f64::INFINITY
        );
    }
}
