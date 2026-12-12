// Adapted from WebKit Source/JavaScriptCore/bytecode/Fits.h,
// BytecodeConventions.h, parser/ResultType.h and runtime/GetPutInfo.h.
// See WEBKIT-LICENSES for the original notices, terms and source paths.

use super::EmitError;
use crate::bytecode::{FIRST_CONSTANT_REGISTER, Opcode, OperandKind, Value, WIDE16, WIDE32, Width};

fn signed(value: i32, width: Width) -> Option<u32> {
    match width {
        Width::Narrow => i8::try_from(value).ok().map(|n| u32::from(n as u8)),
        Width::Wide16 => i16::try_from(value).ok().map(|n| u32::from(n as u16)),
        Width::Wide32 => Some(value as u32),
    }
}

fn register(offset: i32, width: Width) -> Option<u32> {
    let first = match width {
        Width::Narrow => 16,
        Width::Wide16 => 64,
        Width::Wide32 => return Some(offset as u32),
    };
    if offset >= FIRST_CONSTANT_REGISTER {
        signed((offset - FIRST_CONSTANT_REGISTER) + first, width)
    } else if offset < first {
        signed(offset, width)
    } else {
        // An argument in this range would be mistaken for a constant.
        None
    }
}

pub(super) fn pack(kind: OperandKind, value: Value, width: Width) -> Option<u32> {
    use OperandKind as K;
    use Value as V;
    let bits = match (kind, value) {
        (K::VirtualRegister, V::Register(offset)) => return register(offset, width),
        (K::Int, V::Int(n)) | (K::BoundLabel, V::BranchOffset(n)) => return signed(n, width),
        (K::Bool, V::Bool(b)) => u32::from(b),
        (K::Unsigned | K::SymbolTableOrScopeDepth, V::Unsigned(n)) => n,
        (K::ECMAMode, V::Unsigned(n @ 0..=1))
        | (K::PrivateFieldPutKind, V::Unsigned(n @ 0..=2))
        | (K::ProfileTypeBytecodeFlag, V::Unsigned(n @ 0..=4))
        | (K::DebugHookType, V::Unsigned(n @ 0..=8))
        | (K::ErrorTypeWithExtension, V::Unsigned(n @ 0..=9))
        | (K::ResolveType, V::Unsigned(n @ 0..=12))
        | (K::IndexingType | K::JSType | K::ResultType, V::Unsigned(n @ 0..=255)) => n,
        (K::PutByIdFlags, V::PutByIdFlags { direct, strict }) => {
            u32::from(direct) | (u32::from(strict) << 1)
        }
        (K::OperandTypes, V::OperandTypes { first, second }) => {
            if width == Width::Narrow {
                // A zero nibble expands to unknownType. Keep a literal zero wide.
                let compact = |bits| match bits {
                    0x7e => Some(0),
                    1..=15 => Some(u32::from(bits)),
                    _ => None,
                };
                (compact(first)? << 4) | compact(second)?
            } else {
                u32::from(u16::from_le_bytes([first, second]))
            }
        }
        (
            K::GetPutInfo,
            V::GetPutInfo {
                resolve_type: ty @ 0..=12,
                initialization_mode: init @ 0..=3,
                resolve_mode: mode @ 0..=1,
                strict,
            },
        ) => {
            let (ty, init, mode) = (u32::from(ty), u32::from(init), u32::from(mode));
            if width == Width::Wide32 {
                ty | (init << 10) | (mode << 20) | (u32::from(strict) << 30)
            } else {
                mode | (init << 1) | (ty << 3) | (u32::from(strict) << 7)
            }
        }
        _ => return None,
    };
    match width {
        Width::Narrow if bits > 0xff => None,
        Width::Wide16 if bits > 0xffff => None,
        _ => Some(bits),
    }
}

// BytecodeStructs.h emitWithSmallestSizeRequirement and
// bytecompiler/BytecodeGeneratorInlines.h writeOpcode. Roll back a failed
// width trial before trying the next one, without allocating per instruction.
pub(super) fn write(
    bytes: &mut Vec<u8>,
    opcode: &Opcode,
    values: impl Iterator<Item = Value> + Clone,
    minimum: Width,
) -> Result<Width, EmitError> {
    let start = bytes.len();
    'widths: for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
        if (width as u8) < minimum as u8 {
            continue;
        }
        if start
            .checked_add(opcode.size(width))
            .is_none_or(|n| n > u32::MAX as usize)
        {
            return Err(EmitError::StreamTooLarge);
        }
        match width {
            Width::Narrow => {}
            Width::Wide16 => bytes.push(WIDE16),
            Width::Wide32 => bytes.push(WIDE32),
        }
        bytes.push(opcode.id);
        for (spec, value) in opcode.operands.iter().zip(values.clone()) {
            let Some(bits) = pack(spec.kind, value, width) else {
                bytes.truncate(start);
                if width == Width::Wide32 {
                    return Err(EmitError::InvalidOperand {
                        opcode: opcode.id,
                        field: spec.name,
                        value,
                    });
                }
                continue 'widths;
            };
            bytes.extend_from_slice(&bits.to_le_bytes()[..width as usize]);
        }
        debug_assert_eq!(bytes.len() - start, opcode.size(width));
        return Ok(width);
    }
    unreachable!("Wide32 is always tried")
}
