// SPDX-License-Identifier: BSD-3-Clause
//! The shape of each `0xfe` sub-opcode, shared by the validator and the
//! executor.

/// What an atomic instruction does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Load,
    Store,
    Rmw(Rmw),
    CompareExchange,
    Wait,
    Notify,
    Fence,
}

/// The operation of a read-modify-write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rmw {
    Add,
    Sub,
    And,
    Or,
    Xor,
    Exchange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Atomic {
    pub kind: Kind,
    /// The base 2 logarithm of the bytes accessed, which is also the only
    /// alignment the instruction accepts.
    pub log2: u8,
    /// Whether the value operands are `i64`.
    pub wide: bool,
}

impl Atomic {
    pub(crate) fn decode(op: u32) -> Option<Atomic> {
        let atomic = |kind, log2, wide| Some(Atomic { kind, log2, wide });
        match op {
            0x00 => atomic(Kind::Notify, 2, false),
            0x01 => atomic(Kind::Wait, 2, false),
            0x02 => atomic(Kind::Wait, 3, true),
            0x03 => atomic(Kind::Fence, 0, false),
            0x10..=0x4e => {
                // Groups of seven widths, in one order.
                let (log2, wide) = [
                    (2, false),
                    (3, true),
                    (0, false),
                    (1, false),
                    (0, true),
                    (1, true),
                    (2, true),
                ][(op as usize - 0x10) % 7];
                let kind = match (op - 0x10) / 7 {
                    0 => Kind::Load,
                    1 => Kind::Store,
                    2 => Kind::Rmw(Rmw::Add),
                    3 => Kind::Rmw(Rmw::Sub),
                    4 => Kind::Rmw(Rmw::And),
                    5 => Kind::Rmw(Rmw::Or),
                    6 => Kind::Rmw(Rmw::Xor),
                    7 => Kind::Rmw(Rmw::Exchange),
                    _ => Kind::CompareExchange,
                };
                atomic(kind, log2, wide)
            }
            _ => None,
        }
    }
}
