// SPDX-License-Identifier: BSD-3-Clause
//! The shapes of the `0xfd` instructions: what each one pops, pushes and reads
//! after its sub-opcode. The sub-opcodes are those of `WasmSIMDOpcodes.h` in
//! WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b; the validator,
//! the translator and the interpreter all classify through this one table.

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Whether `v128` and the `0xfd` instructions decode.
pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(super) fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

/// The scalar type a lane takes or gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scalar {
    I32,
    I64,
    F32,
    F64,
}

/// The operands and immediates of one instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// `memarg`; `[i32] -> [v128]`. `log2` is the largest alignment.
    Load { log2: u8 },
    /// `memarg`; `[i32 v128] -> []`.
    Store,
    /// 16 bytes; `[] -> [v128]`.
    Const,
    /// 16 lane indices; `[v128 v128] -> [v128]`.
    Shuffle,
    /// `[t] -> [v128]`.
    Splat(Scalar),
    /// lane index; `[v128] -> [t]`.
    Extract { lanes: u8, result: Scalar },
    /// lane index; `[v128 t] -> [v128]`.
    Replace { lanes: u8, value: Scalar },
    /// `[v128] -> [v128]`.
    Unary,
    /// `[v128 v128] -> [v128]`.
    Binary,
    /// `[v128 v128 v128] -> [v128]`.
    Ternary,
    /// `[v128 i32] -> [v128]`.
    Shift,
    /// `[v128] -> [i32]`.
    Test,
    /// `memarg`, lane index; `[i32 v128] -> [v128]`. `log2` is also the lane
    /// size.
    LoadLane { log2: u8 },
    /// `memarg`, lane index; `[i32 v128] -> []`.
    StoreLane { log2: u8 },
}

/// The shape of sub-opcode `op`, or `None` when the engine has no such
/// instruction.
pub(crate) fn shape(op: u32) -> Option<Shape> {
    use Scalar::{F32, F64, I32, I64};
    use Shape::*;
    let lane = |lanes, result| Extract { lanes, result };
    let put = |lanes, value| Replace { lanes, value };
    Some(match op {
        0x00 => Load { log2: 4 },
        0x01..=0x06 => Load { log2: 3 },
        0x07 => Load { log2: 0 },
        0x08 => Load { log2: 1 },
        0x09 => Load { log2: 2 },
        0x0a => Load { log2: 3 },
        0x0b => Store,
        0x0c => Const,
        0x0d => Shuffle,
        0x0f..=0x11 => Splat(I32),
        0x12 => Splat(I64),
        0x13 => Splat(F32),
        0x14 => Splat(F64),
        0x15 | 0x16 => lane(16, I32),
        0x17 => put(16, I32),
        0x18 | 0x19 => lane(8, I32),
        0x1a => put(8, I32),
        0x1b => lane(4, I32),
        0x1c => put(4, I32),
        0x1d => lane(2, I64),
        0x1e => put(2, I64),
        0x1f => lane(4, F32),
        0x20 => put(4, F32),
        0x21 => lane(2, F64),
        0x22 => put(2, F64),
        0x54..=0x57 => LoadLane {
            log2: (op - 0x54) as u8,
        },
        0x58..=0x5b => StoreLane {
            log2: (op - 0x58) as u8,
        },
        0x5c => Load { log2: 2 },
        0x5d => Load { log2: 3 },
        0x53 | 0x63 | 0x64 | 0x83 | 0x84 | 0xa3 | 0xa4 | 0xc3 | 0xc4 => Test,
        0x6b..=0x6d | 0x8b..=0x8d | 0xab..=0xad | 0xcb..=0xcd => Shift,
        0x52 | 0x105..=0x10c | 0x113 => Ternary,
        0x4d
        | 0x5e..=0x62
        | 0x67..=0x6a
        | 0x74
        | 0x75
        | 0x7a
        | 0x7c..=0x81
        | 0x87..=0x8a
        | 0x94
        | 0xa0
        | 0xa1
        | 0xa7..=0xaa
        | 0xc0
        | 0xc1
        | 0xc7..=0xca
        | 0xe0
        | 0xe1
        | 0xe3
        | 0xec
        | 0xed
        | 0xef
        | 0xf8..=0xff
        | 0x101..=0x104 => Unary,
        0x0e
        | 0x23..=0x4c
        | 0x4e..=0x51
        | 0x65
        | 0x66
        | 0x6e..=0x73
        | 0x76..=0x79
        | 0x7b
        | 0x82
        | 0x85
        | 0x86
        | 0x8e..=0x93
        | 0x95..=0x99
        | 0x9b..=0x9f
        | 0xae
        | 0xb1
        | 0xb5..=0xba
        | 0xbc..=0xbf
        | 0xce
        | 0xd1
        | 0xd5..=0xdf
        | 0xe4..=0xeb
        | 0xf0..=0xf7
        | 0x100
        | 0x10d..=0x112 => Binary,
        _ => return None,
    })
}
