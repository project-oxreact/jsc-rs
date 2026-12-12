// SPDX-License-Identifier: BSD-3-Clause
//! Tests for the pure `JSValue64` word model.
//!
//! Three sources of evidence back these checks:
//!
//! * The compiled constants in the evidence kit (`data/llint.tsv` and
//!   `data/release-values.tsv`, Linux x86-64 JSCOnly), typed in below as the
//!   signed values the kit records.
//! * Golden rows produced by a C++ transcription of the pinned inlines (x86-64
//!   truncation intrinsics included) run over the same inputs.
//! * Structural properties over every tag prefix.

use super::*;

fn word(bits: u64) -> ValueBits {
    ValueBits::from_raw(bits)
}

#[test]
fn constants_match_kit_llint_rows() {
    // data/llint.tsv, `constant` rows: expression, signed value.
    assert_eq!(NUMBER_TAG as i64, -562_949_953_421_312); // JSValue::NumberTag
    assert_eq!(NOT_CELL_MASK as i64, -562_949_953_421_310); // JSValue::NotCellMask
    assert_eq!(NATIVE_CALLEE_MASK as i64, -562_949_953_421_305); // JSValue::NativeCalleeMask
    assert_eq!(NATIVE_CALLEE_TAG, 3); // JSValue::NativeCalleeTag
    assert_eq!(LOWEST_OF_HIGH_BITS, 562_949_953_421_312); // JSValue::LowestOfHighBits
    assert_eq!(OTHER_TAG, 2); // JSValue::OtherTag
    assert_eq!(UNDEFINED_TAG, 8); // JSValue::UndefinedTag
    assert_eq!(VALUE_EMPTY, 0); // JSValue::ValueEmpty
    assert_eq!(VALUE_NULL, 2); // JSValue::ValueNull
    assert_eq!(VALUE_DELETED, 4); // JSValue::ValueDeleted
    assert_eq!(VALUE_FALSE, 6); // JSValue::ValueFalse
    assert_eq!(VALUE_TRUE, 7); // JSValue::ValueTrue
    assert_eq!(VALUE_UNDEFINED, 10); // JSValue::ValueUndefined
}

#[test]
fn constants_match_kit_release_value_rows() {
    // data/release-values.tsv.
    assert_eq!(DOUBLE_ENCODE_OFFSET, 562_949_953_421_312); // JSValue::DoubleEncodeOffset
    assert_eq!(size_of::<ValueBits>(), 8); // sizeof(EncodedJSValue)
    assert_eq!(align_of::<ValueBits>(), 8); // alignof(EncodedJSValue)
    // MarkedBlock::atomSize is 16; the alignment every cell address satisfies is the
    // half atom that PreciseAllocation may use.
    assert_eq!(MIN_CELL_ALIGNMENT, 16 / 2);
}

#[test]
fn constants_match_source_literals() {
    // JSCJSValue.h and PureNaN.h spell these out as literals.
    assert_eq!(NUMBER_TAG, 0xfffe_0000_0000_0000);
    assert_eq!(DOUBLE_ENCODE_OFFSET_BIT, 49);
    assert_eq!(MISC_TAG, 0xe);
    assert_eq!(NUMBER_OF_INT52_BITS, 52);
    assert_eq!(NOT_INT52, 0x10_0000_0000_0000);
    assert_eq!(INT52_SHIFT_AMOUNT, 12);
    assert_eq!(PNAN_BITS, 0x7ff8_0000_0000_0000);
    assert_eq!(IMPURE_NAN_BITS, 0xffff_0000_0000_0000);
}

#[test]
fn sentinels_are_distinct_and_classified() {
    let table = [
        (ValueBits::EMPTY, Kind::Empty),
        (ValueBits::DELETED, Kind::Deleted),
        (ValueBits::NULL, Kind::Null),
        (ValueBits::UNDEFINED, Kind::Undefined),
        (ValueBits::FALSE, Kind::False),
        (ValueBits::TRUE, Kind::True),
    ];
    for (i, (a, kind)) in table.iter().enumerate() {
        assert_eq!(a.kind(), *kind);
        assert!(a.is_well_formed());
        assert!(!a.is_number() && !a.is_native_callee());
        for (b, _) in &table[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_eq!(ValueBits::default(), ValueBits::EMPTY);
}

#[test]
fn immediate_predicates() {
    assert!(ValueBits::UNDEFINED.is_undefined() && ValueBits::UNDEFINED.is_undefined_or_null());
    assert!(ValueBits::NULL.is_null() && ValueBits::NULL.is_undefined_or_null());
    assert!(!ValueBits::NULL.is_undefined() && !ValueBits::UNDEFINED.is_null());
    assert!(ValueBits::TRUE.is_true() && ValueBits::TRUE.is_boolean());
    assert!(ValueBits::FALSE.is_false() && ValueBits::FALSE.is_boolean());
    assert_eq!(ValueBits::TRUE.as_bool(), Some(true));
    assert_eq!(ValueBits::FALSE.as_bool(), Some(false));
    assert_eq!(ValueBits::NULL.as_bool(), None);
    assert_eq!(ValueBits::from_bool(true), ValueBits::TRUE);
    assert_eq!(ValueBits::from_bool(false), ValueBits::FALSE);
    // Sentinels are not booleans, nulls or undefined.
    for sentinel in [ValueBits::EMPTY, ValueBits::DELETED] {
        assert!(!sentinel.is_boolean() && !sentinel.is_undefined_or_null());
    }
    // Neighbouring patterns are not booleans or nullish either.
    for bits in [0x1, 0x3, 0x5, 0x8, 0x9, 0xb, 0xe, 0xf] {
        let value = word(bits);
        assert!(!value.is_boolean(), "{value:?}");
        assert!(!value.is_undefined_or_null(), "{value:?}");
    }
}

#[test]
fn int32_encoding_does_not_sign_extend() {
    assert_eq!(ValueBits::from_i32(0).raw(), 0xfffe_0000_0000_0000);
    assert_eq!(ValueBits::from_i32(1).raw(), 0xfffe_0000_0000_0001);
    assert_eq!(ValueBits::from_i32(-1).raw(), 0xfffe_0000_ffff_ffff);
    assert_eq!(ValueBits::from_i32(i32::MIN).raw(), 0xfffe_0000_8000_0000);
    assert_eq!(ValueBits::from_i32(i32::MAX).raw(), 0xfffe_0000_7fff_ffff);
    assert_eq!(
        ValueBits::from_encoded(ValueBits::from_i32(-1).encoded()).raw(),
        0xfffe_0000_ffff_ffff
    );
}

#[test]
fn int32_round_trips() {
    let samples = (-70_000..70_000)
        .chain((i32::MIN..i32::MIN + 70_000).chain(i32::MAX - 70_000..=i32::MAX))
        .chain((0..32).flat_map(|shift| [1_i32 << shift, (1_i32 << shift).wrapping_neg()]));
    for int in samples {
        let value = ValueBits::from_i32(int);
        assert_eq!(value.kind(), Kind::Int32);
        assert!(value.is_number() && value.is_int32() && !value.is_double() && !value.is_cell());
        assert!(value.is_well_formed());
        assert_eq!(value.as_i32(), Some(int));
        assert_eq!(value.as_number(), Some(f64::from(int)));
        assert_eq!(value.as_double(), None);
        assert_eq!(value.is_uint32(), int >= 0);
        assert_eq!(value.as_u32(), (int >= 0).then_some(int as u32));
        assert_eq!(value.as_any_int(), Some(i64::from(int)));
        assert_eq!(value.try_get_as_i32(), Some(int));
        assert_eq!(value.get_u32(), (int >= 0).then_some(int as u32));
    }
}

#[test]
fn int32_accessors_reject_other_words() {
    for value in [
        ValueBits::TRUE,
        ValueBits::NULL,
        ValueBits::EMPTY,
        ValueBits::from_number_purified(0.5),
    ] {
        assert_eq!(value.as_i32(), None);
        assert_eq!(value.as_u32(), None);
    }
    assert_eq!(ValueBits::TRUE.as_i32_for_arithmetic(), Some(1));
    assert_eq!(ValueBits::FALSE.as_i32_for_arithmetic(), Some(0));
    assert_eq!(ValueBits::from_i32(-9).as_i32_for_arithmetic(), Some(-9));
    assert_eq!(ValueBits::NULL.as_i32_for_arithmetic(), None);
}

#[test]
fn int32_predicate_is_the_tag_test_only() {
    // C++ isInt32 ignores bits 32..48, so non-canonical words still pass it; only
    // `is_well_formed` rejects them.
    let odd = word(0xfffe_0001_0000_0000);
    assert!(odd.is_int32());
    assert!(!odd.is_well_formed());
    assert_eq!(odd.as_i32(), Some(0));
    let impure = word(IMPURE_NAN_BITS);
    assert!(impure.is_int32() && !impure.is_well_formed());
}

#[test]
fn unsigned_and_wide_integer_constructors() {
    assert_eq!(ValueBits::from_u32(0), ValueBits::from_i32(0));
    assert_eq!(
        ValueBits::from_u32(i32::MAX as u32),
        ValueBits::from_i32(i32::MAX)
    );
    // The top bit set means the value cannot be an int32, so it becomes a double.
    let big = ValueBits::from_u32(0x8000_0000);
    assert!(big.is_double());
    assert_eq!(big.as_double(), Some(2_147_483_648.0));
    assert_eq!(
        ValueBits::from_u32(u32::MAX).as_double(),
        Some(4_294_967_295.0)
    );
    assert_eq!(
        ValueBits::from_u32(u32::MAX).as_u32_as_any_int(),
        Some(u32::MAX)
    );

    assert_eq!(ValueBits::from_i64(-1), ValueBits::from_i32(-1));
    assert_eq!(
        ValueBits::from_i64(i64::from(i32::MIN)),
        ValueBits::from_i32(i32::MIN)
    );
    assert_eq!(
        ValueBits::from_i64(i64::from(i32::MAX) + 1).as_double(),
        Some(2_147_483_648.0)
    );
    assert_eq!(
        ValueBits::from_i64(i64::from(i32::MIN) - 1).as_double(),
        Some(-2_147_483_649.0)
    );
    assert_eq!(
        ValueBits::from_i64(i64::MIN).as_double(),
        Some(-9_223_372_036_854_775_808.0)
    );
    assert_eq!(
        ValueBits::from_i64(i64::MAX).as_double(),
        Some(9_223_372_036_854_775_808.0)
    );

    assert_eq!(ValueBits::from_u64(7), ValueBits::from_i32(7));
    assert_eq!(
        ValueBits::from_u64(0x8000_0000),
        ValueBits::from_u32(0x8000_0000)
    );
    assert_eq!(
        ValueBits::from_u64(1 << 32).as_double(),
        Some(4_294_967_296.0)
    );
    assert_eq!(
        ValueBits::from_u64(u64::MAX).as_double(),
        Some(18_446_744_073_709_551_616.0)
    );
}

#[test]
fn double_encoding_adds_the_offset() {
    assert_eq!(
        ValueBits::encode_double(1.5).unwrap().raw(),
        1.5_f64.to_bits() + (1 << 49)
    );
    assert_eq!(
        ValueBits::encode_double(0.0).unwrap().raw(),
        0x0002_0000_0000_0000
    );
    assert_eq!(
        ValueBits::encode_double(-0.0).unwrap().raw(),
        0x8002_0000_0000_0000
    );
    // `encode_double` never picks the int32 form, even for integral values.
    let one = ValueBits::encode_double(1.0).unwrap();
    assert!(one.is_double() && !one.is_int32());
    assert_eq!(one.as_i32(), None);
    assert_eq!(one.as_number(), Some(1.0));
    // 0.0 is the lowest-tagged double and must stay distinguishable from the empty word.
    assert!(!ValueBits::encode_double(0.0).unwrap().is_cell());
}

#[test]
fn double_round_trips_bit_for_bit_over_every_prefix() {
    // For every 16-bit prefix, a few low parts. Pure doubles must decode to the same bits;
    // impure ones must be refused.
    let lows = [
        0_u64,
        1,
        2,
        0x7_ffff_ffff_ffff,
        0x8_0000_0000_0000,
        0xffff_ffff_ffff,
    ];
    let mut pure = 0_u32;
    let mut impure = 0_u32;
    for prefix in 0..=u16::MAX {
        for low in lows {
            let bits = (u64::from(prefix) << 48) | (low & 0xffff_ffff_ffff);
            let d = f64::from_bits(bits);
            match ValueBits::encode_double(d) {
                Ok(value) => {
                    pure += 1;
                    assert!(!is_impure_nan(d));
                    assert!(value.is_double(), "{bits:#x}");
                    assert!(value.is_well_formed());
                    assert_eq!(value.as_double().map(f64::to_bits), Some(bits), "{bits:#x}");
                    assert_eq!(value.as_number().map(f64::to_bits), Some(bits));
                }
                Err(error) => {
                    impure += 1;
                    assert!(is_impure_nan(d));
                    assert_eq!(error.bits, bits);
                    // Impure words are exactly those whose encoding would not be a double.
                    let encoded = ValueBits::from_raw(bits.wrapping_add(DOUBLE_ENCODE_OFFSET));
                    assert!(!encoded.is_double());
                }
            }
        }
    }
    // Four of the 65,536 prefixes (0xfffc..=0xffff) are impure.
    assert_eq!(impure, 4 * lows.len() as u32);
    assert_eq!(pure + impure, 65_536 * lows.len() as u32);
}

#[test]
fn impure_nan_boundaries() {
    assert!(is_impure_nan(f64::from_bits(IMPURE_NAN_BITS)));
    assert!(is_impure_nan(f64::from_bits(0xfffc_0000_0000_0000)));
    assert!(is_impure_nan(f64::from_bits(0xfffd_ffff_ffff_ffff)));
    assert!(!is_impure_nan(f64::from_bits(0xfffb_ffff_ffff_ffff)));
    assert!(!is_impure_nan(f64::from_bits(PNAN_BITS)));
    assert!(!is_impure_nan(-f64::from_bits(PNAN_BITS)));
    assert!(!is_impure_nan(f64::NAN) && !is_impure_nan(-f64::NAN));
    assert!(!is_impure_nan(f64::INFINITY) && !is_impure_nan(f64::NEG_INFINITY));
    let error = ValueBits::encode_double(f64::from_bits(IMPURE_NAN_BITS)).unwrap_err();
    assert_eq!(
        error,
        ImpureNaN {
            bits: IMPURE_NAN_BITS
        }
    );
    assert!(error.to_string().contains("0xffff000000000000"));
    assert!(ValueBits::from_number(f64::from_bits(IMPURE_NAN_BITS)).is_err());
}

#[test]
fn purify_nan_replaces_only_nans() {
    for bits in [
        IMPURE_NAN_BITS,
        0xfffc_0000_0000_0001,
        0x7ff0_0000_0000_0001,
        0xfff8_0000_0000_0000,
    ] {
        assert_eq!(purify_nan(f64::from_bits(bits)).to_bits(), PNAN_BITS);
        let word = ValueBits::from_number_purified(f64::from_bits(bits));
        assert_eq!(word, ValueBits::nan());
    }
    for d in [
        0.0,
        -0.0,
        1.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MIN_POSITIVE,
        5e-324,
    ] {
        assert_eq!(purify_nan(d).to_bits(), d.to_bits());
    }
    assert_eq!(ValueBits::nan().raw(), PNAN_BITS + DOUBLE_ENCODE_OFFSET);
    assert!(ValueBits::nan().as_double().is_some_and(f64::is_nan));
    // Purified numbers still pick the int32 form where C++ does.
    assert_eq!(ValueBits::from_number_purified(3.0), ValueBits::from_i32(3));
    assert_eq!(
        ValueBits::from_number_purified(-0.0),
        ValueBits::encode_double(-0.0).unwrap()
    );
}

#[test]
fn from_number_prefers_strict_int32() {
    assert_eq!(ValueBits::from_number(0.0).unwrap(), ValueBits::from_i32(0));
    assert_eq!(
        ValueBits::from_number(-7.0).unwrap(),
        ValueBits::from_i32(-7)
    );
    assert_eq!(
        ValueBits::from_number(2_147_483_647.0).unwrap(),
        ValueBits::from_i32(i32::MAX)
    );
    assert_eq!(
        ValueBits::from_number(-2_147_483_648.0).unwrap(),
        ValueBits::from_i32(i32::MIN)
    );
    // Negative zero must stay a double so the sign survives.
    let negative_zero = ValueBits::from_number(-0.0).unwrap();
    assert!(negative_zero.is_double());
    assert!(
        negative_zero
            .as_double()
            .is_some_and(|d| d.is_sign_negative() && d == 0.0)
    );
    for d in [
        0.5,
        2_147_483_648.0,
        -2_147_483_649.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e300,
    ] {
        assert!(ValueBits::from_number(d).unwrap().is_double(), "{d}");
    }
}

#[test]
fn strict_int32_conversion() {
    assert_eq!(try_convert_to_strict_int32(0.0), Some(0));
    assert_eq!(try_convert_to_strict_int32(-0.0), None);
    assert_eq!(try_convert_to_strict_int32(-1.0), Some(-1));
    assert_eq!(try_convert_to_strict_int32(2_147_483_647.0), Some(i32::MAX));
    assert_eq!(try_convert_to_strict_int32(2_147_483_647.5), None);
    assert_eq!(try_convert_to_strict_int32(2_147_483_648.0), None);
    assert_eq!(
        try_convert_to_strict_int32(-2_147_483_648.0),
        Some(i32::MIN)
    );
    assert_eq!(try_convert_to_strict_int32(-2_147_483_648.5), None);
    assert_eq!(try_convert_to_strict_int32(-0.5), None);
    for d in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(try_convert_to_strict_int32(d), None);
    }
}

#[test]
fn int52_conversion_boundaries() {
    let top = 2.0_f64.powi(51);
    assert_eq!(try_convert_to_int52(0.0), Some(0));
    assert_eq!(try_convert_to_int52(-0.0), None);
    assert_eq!(try_convert_to_int52(top - 1.0), Some((1 << 51) - 1));
    assert_eq!(try_convert_to_int52(top), None);
    assert_eq!(try_convert_to_int52(-top), Some(-(1 << 51)));
    assert_eq!(try_convert_to_int52(-top - 1.0), None);
    assert_eq!(try_convert_to_int52(0.5), None);
    // 2^63 and -2^63 are exact in i64 but far outside Int52.
    assert_eq!(try_convert_to_int52(9_223_372_036_854_775_808.0), None);
    assert_eq!(try_convert_to_int52(-9_223_372_036_854_775_808.0), None);
    for d in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300] {
        assert_eq!(try_convert_to_int52(d), None);
        assert!(!is_int52(d));
    }
    assert!(is_int52(4_294_967_296.0));
}

#[test]
fn any_int_views() {
    let two_pow_32 = ValueBits::encode_double(4_294_967_296.0).unwrap();
    assert_eq!(two_pow_32.as_any_int(), Some(4_294_967_296));
    assert!(two_pow_32.is_any_int());
    assert_eq!(two_pow_32.as_i32_as_any_int(), None);
    assert_eq!(two_pow_32.as_u32_as_any_int(), None);

    // A double that holds an int32 value still counts, because only the word is a double.
    let five = ValueBits::encode_double(5.0).unwrap();
    assert_eq!(five.as_any_int(), Some(5));
    assert_eq!(five.as_i32_as_any_int(), Some(5));
    assert_eq!(five.as_u32_as_any_int(), Some(5));

    let minus = ValueBits::encode_double(-5.0).unwrap();
    assert_eq!(minus.as_i32_as_any_int(), Some(-5));
    assert_eq!(minus.as_u32_as_any_int(), None);

    let max_u32 = ValueBits::encode_double(4_294_967_295.0).unwrap();
    assert_eq!(max_u32.as_u32_as_any_int(), Some(u32::MAX));
    assert_eq!(max_u32.as_i32_as_any_int(), None);

    assert_eq!(ValueBits::encode_double(-0.0).unwrap().as_any_int(), None);
    assert_eq!(ValueBits::encode_double(0.25).unwrap().as_any_int(), None);
    for value in [ValueBits::TRUE, ValueBits::NULL, ValueBits::EMPTY] {
        assert!(!value.is_any_int());
    }
}

#[test]
fn unsigned_and_int32_extraction_from_doubles() {
    let neg_zero = ValueBits::encode_double(-0.0).unwrap();
    // C++ compares `0 == -0.0`, so both extractors accept negative zero.
    assert_eq!(neg_zero.get_u32(), Some(0));
    assert_eq!(neg_zero.try_get_as_i32(), Some(0));

    assert_eq!(
        ValueBits::encode_double(4_294_967_295.0).unwrap().get_u32(),
        Some(u32::MAX)
    );
    assert_eq!(
        ValueBits::encode_double(4_294_967_296.0).unwrap().get_u32(),
        None
    );
    assert_eq!(ValueBits::encode_double(-1.0).unwrap().get_u32(), None);
    assert_eq!(ValueBits::encode_double(1.5).unwrap().get_u32(), None);
    assert_eq!(ValueBits::from_i32(-1).get_u32(), None);

    assert_eq!(
        ValueBits::encode_double(-2_147_483_648.0)
            .unwrap()
            .try_get_as_i32(),
        Some(i32::MIN)
    );
    assert_eq!(
        ValueBits::encode_double(2_147_483_647.0)
            .unwrap()
            .try_get_as_i32(),
        Some(i32::MAX)
    );
    assert_eq!(
        ValueBits::encode_double(2_147_483_648.0)
            .unwrap()
            .try_get_as_i32(),
        None
    );
    assert_eq!(
        ValueBits::encode_double(0.5).unwrap().try_get_as_i32(),
        None
    );
    assert_eq!(ValueBits::nan().try_get_as_i32(), None);
    assert_eq!(ValueBits::nan().get_u32(), None);
    assert_eq!(ValueBits::TRUE.try_get_as_i32(), None);
}

#[test]
fn cell_mask_is_not_authentication() {
    // The kit: "the mask test alone also admits empty and deleted patterns".
    assert!(ValueBits::EMPTY.is_cell());
    assert!(ValueBits::DELETED.is_cell());
    assert_eq!(ValueBits::EMPTY.cell_address(), None);
    assert_eq!(ValueBits::DELETED.cell_address(), None);
    // Nor is a misaligned pattern a cell address, though the mask accepts it.
    assert!(word(0x1).is_cell() && word(0x1).cell_address().is_none());
    assert!(word(0x8).is_cell() && word(0x8).cell_address().is_some());
    assert_eq!(word(0x1).kind(), Kind::Cell);
    assert!(!word(0x1).is_well_formed());
    // Immediates, numbers and native callees are not cells.
    for value in [
        ValueBits::NULL,
        ValueBits::UNDEFINED,
        ValueBits::TRUE,
        ValueBits::FALSE,
        ValueBits::from_i32(0),
        word(0x3),
    ] {
        assert!(!value.is_cell(), "{value:?}");
    }
}

#[test]
fn cell_address_checks() {
    let address = 0x0000_7f12_3456_7890_u64;
    let value = ValueBits::from_cell_address(address).unwrap();
    assert_eq!(value.raw(), address);
    assert!(value.is_cell() && !value.is_number() && !value.is_native_callee());
    assert_eq!(value.kind(), Kind::Cell);
    assert!(value.is_well_formed());
    assert_eq!(value.cell_address().map(NonZeroU64::get), Some(address));

    assert_eq!(ValueBits::from_cell_address(0), Err(CellAddressError::Zero));
    assert_eq!(
        ValueBits::from_cell_address(4),
        Err(CellAddressError::Misaligned)
    );
    assert_eq!(
        ValueBits::from_cell_address(address | 1),
        Err(CellAddressError::Misaligned)
    );
    assert_eq!(
        ValueBits::from_cell_address(address | 2),
        Err(CellAddressError::Misaligned)
    );
    assert_eq!(
        ValueBits::from_cell_address(address | 4),
        Err(CellAddressError::Misaligned)
    );
    assert_eq!(
        ValueBits::from_cell_address(address | (1 << 49)),
        Err(CellAddressError::NumberBits)
    );
    assert_eq!(
        ValueBits::from_cell_address(NUMBER_TAG),
        Err(CellAddressError::NumberBits)
    );
    assert_eq!(
        ValueBits::from_cell_address(u64::MAX),
        Err(CellAddressError::NumberBits)
    );
    // Bit 48 lies outside the number tag, as in the C++ mask.
    assert!(ValueBits::from_cell_address(1 << 48).is_ok());
    assert!(CellAddressError::Misaligned.to_string().contains("aligned"));

    // Every accepted address reads back through the same mask test the engine uses.
    for shift in 3..48 {
        let address = 1_u64 << shift;
        let value = ValueBits::from_cell_address(address).unwrap();
        assert!(value.is_cell());
        assert_eq!(value.cell_address().map(NonZeroU64::get), Some(address));
    }
}

#[test]
fn native_callee_words() {
    let callee = word(0x0000_7f00_0000_1233);
    assert!(callee.is_native_callee());
    assert_eq!(callee.kind(), Kind::NativeCallee);
    assert!(callee.is_well_formed());
    assert!(!callee.is_cell() && !callee.is_number() && !callee.is_boolean());
    assert!(!callee.is_undefined_or_null());
    assert_eq!(callee.cell_address(), None);
    // The test rejects every defined immediate, every number and ordinary cell patterns.
    for value in [
        ValueBits::NULL,
        ValueBits::UNDEFINED,
        ValueBits::TRUE,
        ValueBits::FALSE,
        ValueBits::EMPTY,
        ValueBits::from_i32(3),
    ] {
        assert!(!value.is_native_callee(), "{value:?}");
    }
    assert!(!word(0x0000_7f00_0000_1230).is_native_callee());
    assert!(
        !ValueBits::encode_double(f64::from_bits(0))
            .unwrap()
            .is_native_callee()
    );
    // Only the low three bits matter among the low bits, so 0xb qualifies and 0xf does not.
    assert!(word(0xb).is_native_callee() && !word(0xf).is_native_callee());
}

#[test]
fn kind_partitions_every_word() {
    // Number, cell and other-immediate patterns partition the space of words.
    let lows = [
        0_u64,
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
        9,
        0xa,
        0xb,
        0xc,
        0xd,
        0xe,
        0xf,
        0x10,
        0x18,
        0x7fff_fff0,
        0xffff_ffff,
    ];
    for prefix in 0..=u16::MAX {
        for low in lows {
            let value = word((u64::from(prefix) << 48) | low);
            let number = value.is_number();
            let cell = value.is_cell();
            let other = !number && !cell;
            assert!(!(number && cell), "{value:?}");
            assert_eq!(
                other,
                value.raw() & NUMBER_TAG == 0 && value.raw() & OTHER_TAG != 0
            );
            assert_eq!(
                value.is_int32(),
                number && value.raw() & NUMBER_TAG == NUMBER_TAG
            );
            assert_eq!(value.is_double(), number && !value.is_int32());
            match value.kind() {
                Kind::Int32 => assert!(value.is_int32()),
                Kind::Double => assert!(value.is_double()),
                Kind::Empty | Kind::Deleted | Kind::Cell => assert!(cell),
                Kind::Null | Kind::Undefined | Kind::False | Kind::True => assert!(other),
                Kind::NativeCallee => assert!(other && value.is_native_callee()),
                Kind::Unassigned => assert!(other && !value.is_native_callee()),
            }
            // A decode succeeds exactly when the matching predicate says so.
            assert_eq!(value.as_i32().is_some(), value.is_int32());
            assert_eq!(value.as_double().is_some(), value.is_double());
            assert_eq!(value.as_number().is_some(), number);
            assert_eq!(value.as_bool().is_some(), value.is_boolean());
        }
    }
}

#[test]
fn unassigned_patterns() {
    // Bit 1 is set, but the word is no defined immediate and not a callee.
    for bits in [0xe, 0xa | 0x10, 0x6 | 0x8, 0x2 | 0x4 | 0x40] {
        let value = word(bits);
        assert_eq!(value.kind(), Kind::Unassigned, "{bits:#x}");
        assert!(!value.is_well_formed());
    }
}

#[test]
fn signed_view_round_trips() {
    for bits in [
        0,
        1,
        0x8000_0000_0000_0000,
        u64::MAX,
        NUMBER_TAG,
        0x0002_0000_0000_0000,
    ] {
        let value = word(bits);
        assert_eq!(ValueBits::from_encoded(value.encoded()), value);
        assert_eq!(value.encoded() as u64, bits);
    }
    assert_eq!(
        ValueBits::from_i32(-1).encoded(),
        -562_949_953_421_312 + 4_294_967_295
    );
    assert_eq!(
        format!("{:?}", ValueBits::TRUE),
        "ValueBits(0x0000000000000007)"
    );
}

/// Golden rows: (input bits read as a double, impure, strict int32, int52,
/// `JSValue(double)` word, `JSValue(EncodeAsDouble, d)` word). Produced by running the
/// C++ inline bodies from `JSCJSValue.h`, `JSCJSValueInlines.h`, `PureNaN.h` and
/// `MathExtras.h` (x86-64 path) over these inputs. Words for impure inputs are 0 because
/// C++ asserts instead of encoding them.
#[allow(clippy::type_complexity)]
const GOLDEN: &[(u64, bool, Option<i32>, Option<i64>, u64, u64)] = &[
    (
        0x0000000000000000,
        false,
        Some(0),
        Some(0),
        0xfffe000000000000,
        0x0002000000000000,
    ),
    (
        0x8000000000000000,
        false,
        None,
        None,
        0x8002000000000000,
        0x8002000000000000,
    ),
    (
        0x3ff0000000000000,
        false,
        Some(1),
        Some(1),
        0xfffe000000000001,
        0x3ff2000000000000,
    ),
    (
        0xbff0000000000000,
        false,
        Some(-1),
        Some(-1),
        0xfffe0000ffffffff,
        0xbff2000000000000,
    ),
    (
        0x3fe0000000000000,
        false,
        None,
        None,
        0x3fe2000000000000,
        0x3fe2000000000000,
    ),
    (
        0x41dfffffffc00000,
        false,
        Some(2147483647),
        Some(2147483647),
        0xfffe00007fffffff,
        0x41e1ffffffc00000,
    ),
    (
        0x41e0000000000000,
        false,
        None,
        Some(2147483648),
        0x41e2000000000000,
        0x41e2000000000000,
    ),
    (
        0xc1e0000000000000,
        false,
        Some(-2147483648),
        Some(-2147483648),
        0xfffe000080000000,
        0xc1e2000000000000,
    ),
    (
        0xc1e0000000200000,
        false,
        None,
        Some(-2147483649),
        0xc1e2000000200000,
        0xc1e2000000200000,
    ),
    (
        0x41efffffffe00000,
        false,
        None,
        Some(4294967295),
        0x41f1ffffffe00000,
        0x41f1ffffffe00000,
    ),
    (
        0x41f0000000000000,
        false,
        None,
        Some(4294967296),
        0x41f2000000000000,
        0x41f2000000000000,
    ),
    (
        0x431ffffffffffffc,
        false,
        None,
        Some(2251799813685247),
        0x4321fffffffffffc,
        0x4321fffffffffffc,
    ),
    (
        0xc320000000000000,
        false,
        None,
        Some(-2251799813685248),
        0xc322000000000000,
        0xc322000000000000,
    ),
    (
        0x4320000000000000,
        false,
        None,
        None,
        0x4322000000000000,
        0x4322000000000000,
    ),
    (
        0x4330000000000000,
        false,
        None,
        None,
        0x4332000000000000,
        0x4332000000000000,
    ),
    (
        0x43e0000000000000,
        false,
        None,
        None,
        0x43e2000000000000,
        0x43e2000000000000,
    ),
    (
        0xc3e0000000000000,
        false,
        None,
        None,
        0xc3e2000000000000,
        0xc3e2000000000000,
    ),
    (
        0x7e37e43c8800759c,
        false,
        None,
        None,
        0x7e39e43c8800759c,
        0x7e39e43c8800759c,
    ),
    (
        0x0000000000000001,
        false,
        None,
        None,
        0x0002000000000001,
        0x0002000000000001,
    ),
    (
        0x7ff0000000000000,
        false,
        None,
        None,
        0x7ff2000000000000,
        0x7ff2000000000000,
    ),
    (
        0xfff0000000000000,
        false,
        None,
        None,
        0xfff2000000000000,
        0xfff2000000000000,
    ),
    (
        0x7ff8000000000000,
        false,
        None,
        None,
        0x7ffa000000000000,
        0x7ffa000000000000,
    ),
    (
        0xfff8000000000000,
        false,
        None,
        None,
        0xfffa000000000000,
        0xfffa000000000000,
    ),
    (
        0xffff000000000000,
        true,
        None,
        None,
        0x0000000000000000,
        0x0000000000000000,
    ),
    (
        0xfffc000000000000,
        true,
        None,
        None,
        0x0000000000000000,
        0x0000000000000000,
    ),
    (
        0xfffb000000000000,
        false,
        None,
        None,
        0xfffd000000000000,
        0xfffd000000000000,
    ),
    (
        0x7ff8000000000001,
        false,
        None,
        None,
        0x7ffa000000000001,
        0x7ffa000000000001,
    ),
];

#[test]
fn matches_cpp_golden_rows() {
    for &(bits, impure, strict, int52, number_word, double_word) in GOLDEN {
        let d = f64::from_bits(bits);
        assert_eq!(is_impure_nan(d), impure, "{bits:#x}");
        assert_eq!(try_convert_to_strict_int32(d), strict, "{bits:#x}");
        assert_eq!(try_convert_to_int52(d), int52, "{bits:#x}");
        if impure {
            assert!(ValueBits::from_number(d).is_err());
            assert!(ValueBits::encode_double(d).is_err());
        } else {
            assert_eq!(
                ValueBits::from_number(d).unwrap().raw(),
                number_word,
                "{bits:#x}"
            );
            assert_eq!(
                ValueBits::encode_double(d).unwrap().raw(),
                double_word,
                "{bits:#x}"
            );
        }
    }
}
