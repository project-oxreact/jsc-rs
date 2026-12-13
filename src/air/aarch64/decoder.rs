// SPDX-License-Identifier: BSD-3-Clause
//! A bounded, independent decoder and evaluator for the emitted AArch64
//! subset.
//!
//! The decoder reads the words directly with masks and shifts; it does not
//! call the encoder. The evaluator runs a straight-line or branch-following
//! procedure over a register file and a sparse byte memory, stopping at
//! `ret` or an indirect call. It is a test oracle, not an execution engine:
//! no host code is executed and no executable memory is created.
//!
//! Only the forms this backend emits are decoded. Any other word is an
//! explicit [`DecodeError::Unsupported`].

use std::collections::BTreeMap;

/// A decoded instruction in the bounded subset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoded {
    Movz {
        dst: u8,
        value: u64,
        shift: u32,
        width: u32,
    },
    Movk {
        dst: u8,
        value: u64,
        shift: u32,
        width: u32,
    },
    MovReg {
        dst: u8,
        src: u8,
        width: u32,
    },
    AddReg {
        dst: u8,
        left: u8,
        right: u8,
        width: u32,
    },
    SubReg {
        dst: u8,
        left: u8,
        right: u8,
        width: u32,
    },
    AndReg {
        dst: u8,
        left: u8,
        right: u8,
        width: u32,
    },
    OrrReg {
        dst: u8,
        left: u8,
        right: u8,
        width: u32,
    },
    EorReg {
        dst: u8,
        left: u8,
        right: u8,
        width: u32,
    },
    MulReg {
        dst: u8,
        left: u8,
        right: u8,
        width: u32,
    },
    SDivReg {
        dst: u8,
        left: u8,
        right: u8,
        width: u32,
    },
    UDivReg {
        dst: u8,
        left: u8,
        right: u8,
        width: u32,
    },
    Neg {
        dst: u8,
        src: u8,
        width: u32,
    },
    Not {
        dst: u8,
        src: u8,
        width: u32,
    },
    Lsl {
        dst: u8,
        src: u8,
        shift: u32,
        width: u32,
    },
    Lsr {
        dst: u8,
        src: u8,
        shift: u32,
        width: u32,
    },
    Asr {
        dst: u8,
        src: u8,
        shift: u32,
        width: u32,
    },
    Sxtw {
        dst: u8,
        src: u8,
    },
    Uxtw {
        dst: u8,
        src: u8,
    },
    Csel {
        dst: u8,
        left: u8,
        right: u8,
        condition: u8,
        width: u32,
    },
    AddImm {
        dst: u8,
        src: u8,
        value: u32,
        width: u32,
    },
    SubImm {
        dst: u8,
        src: u8,
        value: u32,
        width: u32,
    },
    AddSpReg {
        src: u8,
        sub: bool,
    },
    CmpReg {
        left: u8,
        right: u8,
        width: u32,
    },
    CmpImm {
        left: u8,
        value: u32,
        width: u32,
    },
    Branch {
        offset: i64,
    },
    BranchCond {
        condition: u8,
        offset: i64,
    },
    Cbz {
        register: u8,
        width: u32,
        non_zero: bool,
        offset: i64,
    },
    Load {
        dst: u8,
        base: u8,
        offset: i64,
        width: u32,
        source_width: u32,
        signed: bool,
        unscaled: bool,
    },
    Store {
        src: u8,
        base: u8,
        offset: i64,
        width: u32,
        unscaled: bool,
    },
    LoadDouble {
        dst: u8,
        base: u8,
        offset: i64,
    },
    StoreDouble {
        src: u8,
        base: u8,
        offset: i64,
    },
    Stp {
        first: u8,
        second: u8,
        base: u8,
        offset: i64,
    },
    Ldp {
        first: u8,
        second: u8,
        base: u8,
        offset: i64,
    },
    StpDouble {
        first: u8,
        second: u8,
        base: u8,
        offset: i64,
    },
    LdpDouble {
        first: u8,
        second: u8,
        base: u8,
        offset: i64,
    },
    PushFpLr,
    PopFpLr,
    FAdd {
        dst: u8,
        left: u8,
        right: u8,
    },
    FSub {
        dst: u8,
        left: u8,
        right: u8,
    },
    FMul {
        dst: u8,
        left: u8,
        right: u8,
    },
    FDiv {
        dst: u8,
        left: u8,
        right: u8,
    },
    FNeg {
        dst: u8,
        src: u8,
    },
    FAbs {
        dst: u8,
        src: u8,
    },
    FSqrt {
        dst: u8,
        src: u8,
    },
    FCmp {
        left: u8,
        right: u8,
    },
    FMove {
        dst: u8,
        src: u8,
    },
    FMoveFromGpr {
        dst: u8,
        src: u8,
    },
    FMoveToGpr {
        dst: u8,
        src: u8,
    },
    FAdd32 {
        dst: u8,
        left: u8,
        right: u8,
    },
    FSub32 {
        dst: u8,
        left: u8,
        right: u8,
    },
    FMul32 {
        dst: u8,
        left: u8,
        right: u8,
    },
    FDiv32 {
        dst: u8,
        left: u8,
        right: u8,
    },
    FNeg32 {
        dst: u8,
        src: u8,
    },
    FAbs32 {
        dst: u8,
        src: u8,
    },
    FSqrt32 {
        dst: u8,
        src: u8,
    },
    FCmp32 {
        left: u8,
        right: u8,
    },
    FCsel32 {
        dst: u8,
        left: u8,
        right: u8,
        condition: u8,
    },
    FCsel {
        dst: u8,
        left: u8,
        right: u8,
        condition: u8,
    },
    FMove32 {
        dst: u8,
        src: u8,
    },
    FMoveFromGpr32 {
        dst: u8,
        src: u8,
    },
    FMoveToGpr32 {
        dst: u8,
        src: u8,
    },
    Scvtf32 {
        dst: u8,
        src: u8,
        width: u32,
    },
    Fcvtzs32 {
        dst: u8,
        src: u8,
        width: u32,
    },
    LoadSingle {
        dst: u8,
        base: u8,
        offset: i64,
    },
    StoreSingle {
        src: u8,
        base: u8,
        offset: i64,
    },
    Scvtf {
        dst: u8,
        src: u8,
        width: u32,
    },
    Fcvtzs {
        dst: u8,
        src: u8,
        width: u32,
    },
    Blr {
        register: u8,
    },
    Adr {
        dst: u8,
        offset: i64,
    },
    Bl {
        offset: i64,
    },
    Br {
        register: u8,
    },
    LoadLiteral {
        dst: u8,
        offset: i64,
    },
    Ret,
}

/// Why a word is outside the bounded decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Length(usize),
    Unsupported(u32),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length(bytes) => {
                write!(f, "instruction bytes length {bytes} is not a multiple of 4")
            }
            Self::Unsupported(word) => write!(
                f,
                "instruction word {word:#010x} is not in the decoder subset"
            ),
        }
    }
}

impl std::error::Error for DecodeError {}

fn bits(word: u32, shift: u32, count: u32) -> u32 {
    (word >> shift) & ((1u32 << count) - 1)
}

fn reg(word: u32, shift: u32) -> u8 {
    bits(word, shift, 5) as u8
}

fn sf(word: u32) -> u32 {
    if word >> 31 != 0 { 8 } else { 4 }
}

fn sign_extend(value: u32, count: u32) -> i64 {
    let shift = 64 - count;
    ((u64::from(value) << shift) as i64) >> shift
}

fn scaled_imm12(word: u32, scale: u32) -> i64 {
    i64::from(bits(word, 10, 12)) * i64::from(scale)
}

fn imm9(word: u32) -> i64 {
    sign_extend(bits(word, 12, 9), 9)
}

fn imm7_scaled(word: u32) -> i64 {
    sign_extend(bits(word, 15, 7), 7) * 8
}

/// Decode one word.
pub fn decode_word(word: u32) -> Result<Decoded, DecodeError> {
    if word == 0xd65f03c0 {
        return Ok(Decoded::Ret);
    }
    if word & 0x9f000000 == 0x10000000 {
        let value = (bits(word, 5, 19) << 2) | bits(word, 29, 2);
        return Ok(Decoded::Adr {
            dst: reg(word, 0),
            offset: sign_extend(value, 21),
        });
    }
    if word & 0xfc000000 == 0x94000000 {
        return Ok(Decoded::Bl {
            offset: sign_extend(bits(word, 0, 26), 26) * 4,
        });
    }
    if word & 0xfffffc1f == 0xd61f0000 {
        return Ok(Decoded::Br {
            register: reg(word, 5),
        });
    }
    if word & 0xff000000 == 0x58000000 {
        return Ok(Decoded::LoadLiteral {
            dst: reg(word, 0),
            offset: sign_extend(bits(word, 5, 19), 19) * 4,
        });
    }
    if word & 0xfffffc1f == 0xd63f0000 {
        return Ok(Decoded::Blr {
            register: reg(word, 5),
        });
    }
    if word & 0xff000010 == 0x54000000 {
        return Ok(Decoded::BranchCond {
            condition: (word & 0xf) as u8,
            offset: sign_extend(bits(word, 5, 19), 19) * 4,
        });
    }
    if word & 0xfc000000 == 0x14000000 {
        return Ok(Decoded::Branch {
            offset: sign_extend(bits(word, 0, 26), 26) * 4,
        });
    }
    if word & 0xff000000 == 0x34000000
        || word & 0xff000000 == 0x35000000
        || word & 0xff000000 == 0xb4000000
        || word & 0xff000000 == 0xb5000000
    {
        let width = if word >> 31 != 0 { 8 } else { 4 };
        let non_zero = word & 0x01000000 != 0;
        return Ok(Decoded::Cbz {
            register: reg(word, 0),
            width,
            non_zero,
            offset: sign_extend(bits(word, 5, 19), 19) * 4,
        });
    }
    if word & 0xff800000 == 0xd2800000 || word & 0xff800000 == 0x52800000 {
        let width = sf(word);
        return Ok(Decoded::Movz {
            dst: reg(word, 0),
            value: u64::from(bits(word, 5, 16)),
            shift: bits(word, 21, 2) * 16,
            width,
        });
    }
    if word & 0xff800000 == 0xf2800000 || word & 0xff800000 == 0x72800000 {
        let width = sf(word);
        return Ok(Decoded::Movk {
            dst: reg(word, 0),
            value: u64::from(bits(word, 5, 16)),
            shift: bits(word, 21, 2) * 16,
            width,
        });
    }
    if word & 0x7f200000 == 0x0b000000 {
        return Ok(Decoded::AddReg {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7f200000 == 0x4b000000 {
        return Ok(Decoded::SubReg {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7f200000 == 0x0a000000 {
        return Ok(Decoded::AndReg {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7fe0fc00 == 0x2a200000 {
        return Ok(Decoded::Not {
            dst: reg(word, 0),
            src: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7f200000 == 0x2a000000 {
        return Ok(Decoded::OrrReg {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7f200000 == 0x4a000000 {
        return Ok(Decoded::EorReg {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7fe0fc00 == 0x1b007c00 {
        return Ok(Decoded::MulReg {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7fe0fc00 == 0x1ac00c00 {
        return Ok(Decoded::SDivReg {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7fe0fc00 == 0x1ac00800 {
        return Ok(Decoded::UDivReg {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7fe00c00 == 0x1a800000 {
        return Ok(Decoded::Csel {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            condition: bits(word, 12, 4) as u8,
            width: sf(word),
        });
    }
    if word & 0xfffffc00 == 0x93407c00 {
        return Ok(Decoded::Sxtw {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0xd3407c00 {
        return Ok(Decoded::Uxtw {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0x7f800000 == 0x53000000 || word & 0x7f800000 == 0x13000000 {
        let width = sf(word);
        let imms = bits(word, 10, 6);
        let immr = bits(word, 16, 6);
        let dst = reg(word, 0);
        let src = reg(word, 5);
        if word & 0x7f800000 == 0x13000000 {
            return Ok(Decoded::Asr {
                dst,
                src,
                shift: immr,
                width,
            });
        }
        if imms == if width == 8 { 63 } else { 31 } {
            return Ok(Decoded::Lsr {
                dst,
                src,
                shift: immr,
                width,
            });
        }
        return Ok(Decoded::Lsl {
            dst,
            src,
            shift: (if width == 8 { 63 } else { 31 }) - imms,
            width,
        });
    }
    if word & 0x7f000000 == 0x11000000 || word & 0x7f000000 == 0x51000000 {
        let sub = word & 0x40000000 != 0;
        let value = bits(word, 10, 12);
        let dst = reg(word, 0);
        let src = reg(word, 5);
        return if sub {
            Ok(Decoded::SubImm {
                dst,
                src,
                value,
                width: sf(word),
            })
        } else {
            Ok(Decoded::AddImm {
                dst,
                src,
                value,
                width: sf(word),
            })
        };
    }
    if word & 0x7f200000 == 0x0b200000 || word & 0x7f200000 == 0x4b200000 {
        return Ok(Decoded::AddSpReg {
            src: reg(word, 16),
            sub: word & 0x40000000 != 0,
        });
    }
    if word & 0x7f20001f == 0x6b00001f {
        return Ok(Decoded::CmpReg {
            left: reg(word, 5),
            right: reg(word, 16),
            width: sf(word),
        });
    }
    if word & 0x7f00001f == 0x7100001f {
        return Ok(Decoded::CmpImm {
            left: reg(word, 5),
            value: bits(word, 10, 12),
            width: sf(word),
        });
    }
    if word & 0xffe0fc00 == 0x1e202800 {
        return Ok(Decoded::FAdd32 {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xffe0fc00 == 0x1e203800 {
        return Ok(Decoded::FSub32 {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xffe0fc00 == 0x1e200800 {
        return Ok(Decoded::FMul32 {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xffe0fc00 == 0x1e201800 {
        return Ok(Decoded::FDiv32 {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xfffffc00 == 0x1e214000 {
        return Ok(Decoded::FNeg32 {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x1e20c000 {
        return Ok(Decoded::FAbs32 {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x1e21c000 {
        return Ok(Decoded::FSqrt32 {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xffe00c00 == 0x1e200c00 {
        return Ok(Decoded::FCsel32 {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            condition: bits(word, 12, 4) as u8,
        });
    }
    if word & 0xffe00c00 == 0x1e600c00 {
        return Ok(Decoded::FCsel {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
            condition: bits(word, 12, 4) as u8,
        });
    }
    if word & 0xffe0fc1f == 0x1e202000 {
        return Ok(Decoded::FCmp32 {
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xfffffc00 == 0x1e204000 {
        return Ok(Decoded::FMove32 {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x1e270000 {
        return Ok(Decoded::FMoveFromGpr32 {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x1e260000 {
        return Ok(Decoded::FMoveToGpr32 {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x1e220000 || word & 0xfffffc00 == 0x9e220000 {
        return Ok(Decoded::Scvtf32 {
            dst: reg(word, 0),
            src: reg(word, 5),
            width: sf(word),
        });
    }
    if word & 0xfffffc00 == 0x1e380000 || word & 0xfffffc00 == 0x9e380000 {
        return Ok(Decoded::Fcvtzs32 {
            dst: reg(word, 0),
            src: reg(word, 5),
            width: sf(word),
        });
    }
    if word & 0xffc00000 == 0xbd400000 {
        return Ok(Decoded::LoadSingle {
            dst: reg(word, 0),
            base: reg(word, 5),
            offset: scaled_imm12(word, 4),
        });
    }
    if word & 0xffc00000 == 0xbd000000 {
        return Ok(Decoded::StoreSingle {
            src: reg(word, 0),
            base: reg(word, 5),
            offset: scaled_imm12(word, 4),
        });
    }
    if word & 0xffe0fc00 == 0x1e602800 {
        return Ok(Decoded::FAdd {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xffe0fc00 == 0x1e603800 {
        return Ok(Decoded::FSub {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xffe0fc00 == 0x1e600800 {
        return Ok(Decoded::FMul {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xffe0fc00 == 0x1e601800 {
        return Ok(Decoded::FDiv {
            dst: reg(word, 0),
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xfffffc00 == 0x1e614000 {
        return Ok(Decoded::FNeg {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x1e60c000 {
        return Ok(Decoded::FAbs {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x1e61c000 {
        return Ok(Decoded::FSqrt {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xffe0fc1f == 0x1e602000 {
        return Ok(Decoded::FCmp {
            left: reg(word, 5),
            right: reg(word, 16),
        });
    }
    if word & 0xfffffc00 == 0x1e604000 {
        return Ok(Decoded::FMove {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x9e670000 {
        return Ok(Decoded::FMoveFromGpr {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x9e660000 {
        return Ok(Decoded::FMoveToGpr {
            dst: reg(word, 0),
            src: reg(word, 5),
        });
    }
    if word & 0xfffffc00 == 0x9e620000 || word & 0xfffffc00 == 0x1e620000 {
        return Ok(Decoded::Scvtf {
            dst: reg(word, 0),
            src: reg(word, 5),
            width: sf(word),
        });
    }
    if word & 0xfffffc00 == 0x9e780000 || word & 0xfffffc00 == 0x1e780000 {
        return Ok(Decoded::Fcvtzs {
            dst: reg(word, 0),
            src: reg(word, 5),
            width: sf(word),
        });
    }
    if word & 0xffc00000 == 0x39400000
        || word & 0xffc00000 == 0x79400000
        || word & 0xffc00000 == 0xb9400000
        || word & 0xffc00000 == 0xf9400000
    {
        let width = match word & 0xffc00000 {
            0x39400000 => 1,
            0x79400000 => 2,
            0xb9400000 => 4,
            _ => 8,
        };
        return Ok(Decoded::Load {
            dst: reg(word, 0),
            base: reg(word, 5),
            offset: scaled_imm12(word, width),
            width,
            source_width: width,
            signed: false,
            unscaled: false,
        });
    }
    if word & 0xffc00000 == 0x39000000
        || word & 0xffc00000 == 0x79000000
        || word & 0xffc00000 == 0xb9000000
        || word & 0xffc00000 == 0xf9000000
    {
        let width = match word & 0xffc00000 {
            0x39000000 => 1,
            0x79000000 => 2,
            0xb9000000 => 4,
            _ => 8,
        };
        return Ok(Decoded::Store {
            src: reg(word, 0),
            base: reg(word, 5),
            offset: scaled_imm12(word, width),
            width,
            unscaled: false,
        });
    }
    if word & 0xffc00000 == 0x38400000
        || word & 0xffc00000 == 0x78400000
        || word & 0xffc00000 == 0xb8400000
        || word & 0xffc00000 == 0xf8400000
    {
        let width = match word & 0xffc00000 {
            0x38400000 => 1,
            0x78400000 => 2,
            0xb8400000 => 4,
            _ => 8,
        };
        return Ok(Decoded::Load {
            dst: reg(word, 0),
            base: reg(word, 5),
            offset: imm9(word),
            width,
            source_width: width,
            signed: false,
            unscaled: true,
        });
    }
    if word & 0xffc00000 == 0x38000000
        || word & 0xffc00000 == 0x78000000
        || word & 0xffc00000 == 0xb8000000
        || word & 0xffc00000 == 0xf8000000
    {
        let width = match word & 0xffc00000 {
            0x38000000 => 1,
            0x78000000 => 2,
            0xb8000000 => 4,
            _ => 8,
        };
        return Ok(Decoded::Store {
            src: reg(word, 0),
            base: reg(word, 5),
            offset: imm9(word),
            width,
            unscaled: true,
        });
    }
    if word & 0xffc00000 == 0x39800000
        || word & 0xffc00000 == 0x39c00000
        || word & 0xffc00000 == 0x79800000
        || word & 0xffc00000 == 0x79c00000
        || word & 0xffc00000 == 0xb9800000
    {
        let (width, source_width) = match word & 0xffc00000 {
            0x39800000 => (8, 1),
            0x39c00000 => (4, 1),
            0x79800000 => (8, 2),
            0x79c00000 => (4, 2),
            _ => (8, 4),
        };
        return Ok(Decoded::Load {
            dst: reg(word, 0),
            base: reg(word, 5),
            offset: scaled_imm12(word, source_width),
            width,
            source_width,
            signed: true,
            unscaled: false,
        });
    }
    if word & 0xffc00000 == 0xfd400000 {
        return Ok(Decoded::LoadDouble {
            dst: reg(word, 0),
            base: reg(word, 5),
            offset: scaled_imm12(word, 8),
        });
    }
    if word & 0xffc00000 == 0xfd000000 {
        return Ok(Decoded::StoreDouble {
            src: reg(word, 0),
            base: reg(word, 5),
            offset: scaled_imm12(word, 8),
        });
    }
    if word & 0xffc00000 == 0xa9000000 {
        return Ok(Decoded::Stp {
            first: reg(word, 0),
            second: reg(word, 10),
            base: reg(word, 5),
            offset: imm7_scaled(word),
        });
    }
    if word & 0xffc00000 == 0xa9400000 {
        return Ok(Decoded::Ldp {
            first: reg(word, 0),
            second: reg(word, 10),
            base: reg(word, 5),
            offset: imm7_scaled(word),
        });
    }
    if word & 0xffc00000 == 0x6d000000 {
        return Ok(Decoded::StpDouble {
            first: reg(word, 0),
            second: reg(word, 10),
            base: reg(word, 5),
            offset: imm7_scaled(word),
        });
    }
    if word & 0xffc00000 == 0x6d400000 {
        return Ok(Decoded::LdpDouble {
            first: reg(word, 0),
            second: reg(word, 10),
            base: reg(word, 5),
            offset: imm7_scaled(word),
        });
    }
    if word & 0xffc00000 == 0xa9800000 {
        return Ok(Decoded::PushFpLr);
    }
    if word & 0xffc00000 == 0xa8c00000 {
        return Ok(Decoded::PopFpLr);
    }
    Err(DecodeError::Unsupported(word))
}

/// Decode a byte stream.
pub fn decode(bytes: &[u8]) -> Result<Vec<Decoded>, DecodeError> {
    let (words, tail) = bytes.as_chunks::<4>();
    if !tail.is_empty() {
        return Err(DecodeError::Length(bytes.len()));
    }
    words
        .iter()
        .map(|&word| decode_word(u32::from_le_bytes(word)))
        .collect()
}

/// Integer condition flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub negative: bool,
    pub zero: bool,
    pub carry: bool,
    pub overflow: bool,
}

impl Flags {
    fn from_sub(left: u64, right: u64, width: u32) -> Self {
        let result = left.wrapping_sub(right);
        let sign = 1u64 << (width * 8 - 1);
        let mask = if width == 8 {
            u64::MAX
        } else {
            u64::from(u32::MAX)
        };
        let result = result & mask;
        Self {
            negative: result & sign != 0,
            zero: result == 0,
            carry: left >= right,
            overflow: ((left ^ right) & (left ^ result) & sign) != 0,
        }
    }

    /// Evaluate a condition code.
    pub fn condition(self, condition: u8) -> bool {
        match condition {
            0x0 => self.zero,                                    // eq
            0x1 => !self.zero,                                   // ne
            0x2 => self.carry,                                   // cs
            0x3 => !self.carry,                                  // cc
            0x4 => self.negative,                                // mi
            0x5 => !self.negative,                               // pl
            0x6 => self.overflow,                                // vs
            0x7 => !self.overflow,                               // vc
            0x8 => self.carry && !self.zero,                     // hi
            0x9 => !self.carry || self.zero,                     // ls
            0xa => self.negative == self.overflow,               // ge
            0xb => self.negative != self.overflow,               // lt
            0xc => !self.zero && self.negative == self.overflow, // gt
            0xd => self.zero || self.negative != self.overflow,  // le
            0xe => true,                                         // al
            _ => false,                                          // nv
        }
    }
}

/// Why the bounded evaluator stopped or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunError {
    Decode(DecodeError),
    OutOfBounds(usize),
    Budget,
    Unsupported(Decoded),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Decode(error) => write!(f, "{error}"),
            Self::OutOfBounds(pc) => write!(f, "program counter {pc} is outside the stream"),
            Self::Budget => write!(f, "instruction budget exhausted"),
            Self::Unsupported(instruction) => write!(f, "{instruction:?} is not evaluable"),
        }
    }
}

impl std::error::Error for RunError {}

/// How the bounded evaluator stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Ret,
    Call { register: u8, target: u64 },
    Budget,
}

/// A small register and memory model for emitted effects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub gp: [u64; 31],
    pub fp: [u64; 32],
    pub memory: BTreeMap<u64, u8>,
    pub sp: u64,
    pub flags: Flags,
    pub pc: usize,
}

impl Machine {
    #[must_use]
    pub fn new(sp: u64) -> Self {
        Self {
            gp: [0; 31],
            fp: [0; 32],
            memory: BTreeMap::new(),
            sp,
            flags: Flags::default(),
            pc: 0,
        }
    }

    fn data(&self, register: u8) -> u64 {
        if register == 31 {
            0
        } else {
            self.gp[usize::from(register)]
        }
    }

    fn set_data(&mut self, register: u8, value: u64) {
        if register != 31 {
            self.gp[usize::from(register)] = value;
        }
    }

    fn address(&self, register: u8) -> u64 {
        if register == 31 {
            self.sp
        } else {
            self.gp[usize::from(register)]
        }
    }

    /// Read `width` little-endian bytes from the model memory.
    #[must_use]
    pub fn read(&self, address: u64, width: u32) -> u64 {
        self.read_memory(address, width)
    }

    fn read_memory(&self, address: u64, width: u32) -> u64 {
        let mut value = 0u64;
        for index in 0..width {
            let byte = self
                .memory
                .get(&(address.wrapping_add(u64::from(index))))
                .copied()
                .unwrap_or(0);
            value |= u64::from(byte) << (index * 8);
        }
        value
    }

    fn write_memory(&mut self, address: u64, width: u32, value: u64) {
        for index in 0..width {
            self.memory.insert(
                address.wrapping_add(u64::from(index)),
                (value >> (index * 8)) as u8,
            );
        }
    }

    fn f64(&self, register: u8) -> f64 {
        f64::from_bits(self.fp[usize::from(register)])
    }

    fn f32(&self, register: u8) -> f32 {
        f32::from_bits(self.fp[usize::from(register)] as u32)
    }

    fn set_f32(&mut self, register: u8, value: f32) {
        self.fp[usize::from(register)] = u64::from(value.to_bits());
    }

    fn set_f64(&mut self, register: u8, value: f64) {
        self.fp[usize::from(register)] = value.to_bits();
    }

    /// Run from `start` bytes until `ret`, an indirect call, or `budget`.
    pub fn run(&mut self, bytes: &[u8], start: usize, budget: usize) -> Result<Stop, RunError> {
        for (index, byte) in bytes.iter().copied().enumerate() {
            self.memory.insert(index as u64, byte);
        }
        self.pc = start;
        for _ in 0..budget {
            if self.pc + 4 > bytes.len() {
                return Err(RunError::OutOfBounds(self.pc));
            }
            let word = u32::from_le_bytes([
                bytes[self.pc],
                bytes[self.pc + 1],
                bytes[self.pc + 2],
                bytes[self.pc + 3],
            ]);
            let instruction = decode_word(word).map_err(RunError::Decode)?;
            self.pc += 4;
            if let Some(stop) = self.step(instruction)? {
                return Ok(stop);
            }
        }
        Ok(Stop::Budget)
    }

    fn step(&mut self, instruction: Decoded) -> Result<Option<Stop>, RunError> {
        match instruction {
            Decoded::Ret => return Ok(Some(Stop::Ret)),
            Decoded::Adr { dst, offset } => {
                let address = (self.pc as i64 - 4 + offset) as u64;
                self.set_data(dst, address);
            }
            Decoded::Br { register } => {
                self.pc = self.data(register) as usize;
            }
            Decoded::Bl { .. } | Decoded::LoadLiteral { .. } => {
                return Err(RunError::Unsupported(instruction));
            }
            Decoded::Blr { register } => {
                let target = self.data(register);
                self.gp[30] = self.pc as u64;
                return Ok(Some(Stop::Call { register, target }));
            }
            Decoded::Movz {
                dst,
                value,
                shift,
                width,
            } => {
                let value = value << shift;
                self.set_data(dst, mask(value, width));
            }
            Decoded::Movk {
                dst,
                value,
                shift,
                width,
            } => {
                let mask = 0xffffu64 << shift;
                let old = self.data(dst) & !mask;
                self.set_data(dst, mask_value(old | (value << shift), width));
            }
            Decoded::MovReg { dst, src, width } => {
                let value = mask(self.data(src), width);
                self.set_data(dst, value);
            }
            Decoded::AddReg {
                dst,
                left,
                right,
                width,
            } => {
                let value = self.data(left).wrapping_add(self.data(right));
                self.set_data(dst, mask(value, width));
            }
            Decoded::SubReg {
                dst,
                left,
                right,
                width,
            } => {
                let value = self.data(left).wrapping_sub(self.data(right));
                self.set_data(dst, mask(value, width));
            }
            Decoded::AndReg {
                dst,
                left,
                right,
                width,
            } => {
                let value = self.data(left) & self.data(right);
                self.set_data(dst, mask(value, width));
            }
            Decoded::OrrReg {
                dst,
                left,
                right,
                width,
            } => {
                let value = self.data(left) | self.data(right);
                self.set_data(dst, mask(value, width));
            }
            Decoded::EorReg {
                dst,
                left,
                right,
                width,
            } => {
                let value = self.data(left) ^ self.data(right);
                self.set_data(dst, mask(value, width));
            }
            Decoded::MulReg {
                dst,
                left,
                right,
                width,
            } => {
                let value = self.data(left).wrapping_mul(self.data(right));
                self.set_data(dst, mask(value, width));
            }
            Decoded::SDivReg {
                dst,
                left,
                right,
                width,
            } => {
                let divisor = signed(self.data(right), width);
                let value = if divisor == 0 {
                    0
                } else {
                    signed(self.data(left), width).wrapping_div(divisor)
                };
                self.set_data(dst, mask(value as u64, width));
            }
            Decoded::UDivReg {
                dst,
                left,
                right,
                width,
            } => {
                let divisor = mask(self.data(right), width);
                let value = mask(self.data(left), width)
                    .checked_div(divisor)
                    .unwrap_or(0);
                self.set_data(dst, value);
            }
            Decoded::Neg { dst, src, width } => {
                let value = 0u64.wrapping_sub(self.data(src));
                self.set_data(dst, mask(value, width));
            }
            Decoded::Not { dst, src, width } => {
                let value = !self.data(src);
                self.set_data(dst, mask(value, width));
            }
            Decoded::Lsl {
                dst,
                src,
                shift,
                width,
            } => {
                let value = self.data(src) << shift;
                self.set_data(dst, mask(value, width));
            }
            Decoded::Lsr {
                dst,
                src,
                shift,
                width,
            } => {
                let value = mask(self.data(src), width) >> shift;
                self.set_data(dst, value);
            }
            Decoded::Asr {
                dst,
                src,
                shift,
                width,
            } => {
                let value = signed(self.data(src), width) >> shift;
                self.set_data(dst, mask(value as u64, width));
            }
            Decoded::Sxtw { dst, src } => {
                let value = self.data(src) as u32 as i32 as i64 as u64;
                self.set_data(dst, value);
            }
            Decoded::Uxtw { dst, src } => {
                let value = self.data(src) as u32 as u64;
                self.set_data(dst, value);
            }
            Decoded::Csel {
                dst,
                left,
                right,
                condition,
                width,
            } => {
                let value = if self.flags.condition(condition) {
                    self.data(left)
                } else {
                    self.data(right)
                };
                self.set_data(dst, mask(value, width));
            }
            Decoded::AddImm {
                dst,
                src,
                value,
                width,
            } => {
                let base = if src == 31 { self.sp } else { self.data(src) };
                let result = mask(base.wrapping_add(u64::from(value)), width);
                if dst == 31 {
                    self.sp = result;
                } else {
                    self.gp[usize::from(dst)] = result;
                }
            }
            Decoded::SubImm {
                dst,
                src,
                value,
                width,
            } => {
                let base = if src == 31 { self.sp } else { self.data(src) };
                let result = mask(base.wrapping_sub(u64::from(value)), width);
                if dst == 31 {
                    self.sp = result;
                } else {
                    self.gp[usize::from(dst)] = result;
                }
            }
            Decoded::AddSpReg { src, sub } => {
                let value = self.data(src);
                self.sp = if sub {
                    self.sp.wrapping_sub(value)
                } else {
                    self.sp.wrapping_add(value)
                };
            }
            Decoded::CmpReg { left, right, width } => {
                self.flags = Flags::from_sub(self.data(left), self.data(right), width);
            }
            Decoded::CmpImm { left, value, width } => {
                self.flags = Flags::from_sub(self.data(left), u64::from(value), width);
            }
            Decoded::Branch { offset } => {
                self.pc = ((self.pc as i64 - 4).wrapping_add(offset)) as usize;
            }
            Decoded::BranchCond { condition, offset } => {
                if self.flags.condition(condition) {
                    self.pc = ((self.pc as i64 - 4).wrapping_add(offset)) as usize;
                }
            }
            Decoded::Cbz {
                register,
                width,
                non_zero,
                offset,
            } => {
                let value = mask(self.data(register), width);
                if (value != 0) == non_zero {
                    self.pc = ((self.pc as i64 - 4).wrapping_add(offset)) as usize;
                }
            }
            Decoded::Load {
                dst,
                base,
                offset,
                width,
                source_width,
                signed: is_signed,
                ..
            } => {
                let address = self.address(base).wrapping_add_signed(offset);
                let raw = self.read_memory(address, source_width);
                let value = if is_signed {
                    mask(sign_extend(raw as u32, source_width * 8) as u64, width)
                } else {
                    mask(raw, width)
                };
                self.set_data(dst, value);
            }
            Decoded::Store {
                src,
                base,
                offset,
                width,
                ..
            } => {
                let address = self.address(base).wrapping_add_signed(offset);
                self.write_memory(address, width, self.data(src));
            }
            Decoded::LoadDouble { dst, base, offset } => {
                let address = self.address(base).wrapping_add_signed(offset);
                self.fp[usize::from(dst)] = self.read_memory(address, 8);
            }
            Decoded::StoreDouble { src, base, offset } => {
                let address = self.address(base).wrapping_add_signed(offset);
                self.write_memory(address, 8, self.fp[usize::from(src)]);
            }
            Decoded::Stp {
                first,
                second,
                base,
                offset,
            } => {
                let address = self.address(base).wrapping_add_signed(offset);
                self.write_memory(address, 8, self.data(first));
                self.write_memory(address + 8, 8, self.data(second));
            }
            Decoded::Ldp {
                first,
                second,
                base,
                offset,
            } => {
                let address = self.address(base).wrapping_add_signed(offset);
                let first_value = self.read_memory(address, 8);
                let second_value = self.read_memory(address + 8, 8);
                self.set_data(first, first_value);
                self.set_data(second, second_value);
            }
            Decoded::StpDouble {
                first,
                second,
                base,
                offset,
            } => {
                let address = self.address(base).wrapping_add_signed(offset);
                self.write_memory(address, 8, self.fp[usize::from(first)]);
                self.write_memory(address + 8, 8, self.fp[usize::from(second)]);
            }
            Decoded::LdpDouble {
                first,
                second,
                base,
                offset,
            } => {
                let address = self.address(base).wrapping_add_signed(offset);
                let first_value = self.read_memory(address, 8);
                let second_value = self.read_memory(address + 8, 8);
                self.fp[usize::from(first)] = first_value;
                self.fp[usize::from(second)] = second_value;
            }
            Decoded::PushFpLr => {
                self.sp = self.sp.wrapping_sub(16);
                self.write_memory(self.sp, 8, self.gp[29]);
                self.write_memory(self.sp + 8, 8, self.gp[30]);
            }
            Decoded::PopFpLr => {
                self.gp[29] = self.read_memory(self.sp, 8);
                self.gp[30] = self.read_memory(self.sp + 8, 8);
                self.sp = self.sp.wrapping_add(16);
            }
            Decoded::FAdd { dst, left, right } => {
                self.set_f64(dst, self.f64(left) + self.f64(right));
            }
            Decoded::FSub { dst, left, right } => {
                self.set_f64(dst, self.f64(left) - self.f64(right));
            }
            Decoded::FMul { dst, left, right } => {
                self.set_f64(dst, self.f64(left) * self.f64(right));
            }
            Decoded::FDiv { dst, left, right } => {
                self.set_f64(dst, self.f64(left) / self.f64(right));
            }
            Decoded::FNeg { dst, src } => self.set_f64(dst, -self.f64(src)),
            Decoded::FAbs { dst, src } => self.set_f64(dst, self.f64(src).abs()),
            Decoded::FSqrt { dst, src } => self.set_f64(dst, self.f64(src).sqrt()),
            Decoded::FCmp { left, right } => {
                let left = self.f64(left);
                let right = self.f64(right);
                self.flags = if left.is_nan() || right.is_nan() {
                    Flags {
                        negative: false,
                        zero: false,
                        carry: true,
                        overflow: true,
                    }
                } else if left < right {
                    Flags {
                        negative: true,
                        zero: false,
                        carry: false,
                        overflow: false,
                    }
                } else if left == right {
                    Flags {
                        negative: false,
                        zero: true,
                        carry: true,
                        overflow: false,
                    }
                } else {
                    Flags {
                        negative: false,
                        zero: false,
                        carry: true,
                        overflow: false,
                    }
                };
            }
            Decoded::FMove { dst, src } => {
                self.fp[usize::from(dst)] = self.fp[usize::from(src)];
            }
            Decoded::FMoveFromGpr { dst, src } => {
                self.fp[usize::from(dst)] = self.data(src);
            }
            Decoded::FMoveToGpr { dst, src } => {
                self.set_data(dst, self.fp[usize::from(src)]);
            }
            Decoded::FAdd32 { dst, left, right } => {
                self.set_f32(dst, self.f32(left) + self.f32(right));
            }
            Decoded::FSub32 { dst, left, right } => {
                self.set_f32(dst, self.f32(left) - self.f32(right));
            }
            Decoded::FMul32 { dst, left, right } => {
                self.set_f32(dst, self.f32(left) * self.f32(right));
            }
            Decoded::FDiv32 { dst, left, right } => {
                self.set_f32(dst, self.f32(left) / self.f32(right));
            }
            Decoded::FNeg32 { dst, src } => self.set_f32(dst, -self.f32(src)),
            Decoded::FAbs32 { dst, src } => self.set_f32(dst, self.f32(src).abs()),
            Decoded::FSqrt32 { dst, src } => self.set_f32(dst, self.f32(src).sqrt()),
            Decoded::FCsel32 {
                dst,
                left,
                right,
                condition,
            } => {
                let value = if self.flags.condition(condition) {
                    self.f32(left)
                } else {
                    self.f32(right)
                };
                self.set_f32(dst, value);
            }
            Decoded::FCsel {
                dst,
                left,
                right,
                condition,
            } => {
                let value = if self.flags.condition(condition) {
                    self.f64(left)
                } else {
                    self.f64(right)
                };
                self.set_f64(dst, value);
            }
            Decoded::FCmp32 { left, right } => {
                let left = self.f32(left);
                let right = self.f32(right);
                self.flags = if left.is_nan() || right.is_nan() {
                    Flags {
                        negative: false,
                        zero: false,
                        carry: true,
                        overflow: true,
                    }
                } else if left < right {
                    Flags {
                        negative: true,
                        zero: false,
                        carry: false,
                        overflow: false,
                    }
                } else if left == right {
                    Flags {
                        negative: false,
                        zero: true,
                        carry: true,
                        overflow: false,
                    }
                } else {
                    Flags {
                        negative: false,
                        zero: false,
                        carry: true,
                        overflow: false,
                    }
                };
            }
            Decoded::FMove32 { dst, src } => {
                self.fp[usize::from(dst)] = self.fp[usize::from(src)] & u64::from(u32::MAX);
            }
            Decoded::FMoveFromGpr32 { dst, src } => {
                self.fp[usize::from(dst)] = self.data(src) & u64::from(u32::MAX);
            }
            Decoded::FMoveToGpr32 { dst, src } => {
                self.set_data(dst, self.fp[usize::from(src)] & u64::from(u32::MAX));
            }
            Decoded::Scvtf32 { dst, src, width } => {
                self.set_f32(dst, signed(self.data(src), width) as f32);
            }
            Decoded::Fcvtzs32 { dst, src, width } => {
                let value = self.f32(src).trunc() as i64;
                self.set_data(dst, mask(value as u64, width));
            }
            Decoded::LoadSingle { dst, base, offset } => {
                let address = self.address(base).wrapping_add_signed(offset);
                self.fp[usize::from(dst)] = self.read_memory(address, 4);
            }
            Decoded::StoreSingle { src, base, offset } => {
                let address = self.address(base).wrapping_add_signed(offset);
                self.write_memory(address, 4, self.fp[usize::from(src)]);
            }
            Decoded::Scvtf { dst, src, width } => {
                self.set_f64(dst, signed(self.data(src), width) as f64);
            }
            Decoded::Fcvtzs { dst, src, width } => {
                let value = self.f64(src).trunc() as i64;
                self.set_data(dst, mask(value as u64, width));
            }
        }
        Ok(None)
    }
}

fn mask(value: u64, width: u32) -> u64 {
    if width == 8 {
        value
    } else {
        value & u64::from(u32::MAX)
    }
}

fn mask_value(value: u64, width: u32) -> u64 {
    mask(value, width)
}

fn signed(value: u64, width: u32) -> i64 {
    if width == 8 {
        value as i64
    } else {
        value as u32 as i32 as i64
    }
}
