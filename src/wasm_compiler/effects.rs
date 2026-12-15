// SPDX-License-Identifier: BSD-3-Clause
//! Type the continuations of checked runtime effects. Memory is always
//! accessed through State after spilling, never through a hoisted pointer.

use super::*;
use crate::wasm::{
    atomics::Kind as AtomicKind,
    simd::{self, Shape},
};
use crate::wasm_exec::gc::{self, Access};

pub(super) fn memory(op: Op, layout: &mut Vec<Slot>) -> Option<()> {
    use Type::*;
    let word = |stack: &mut Vec<Slot>| (stack.pop()? == Slot::Number(Int32)).then_some(());
    match op {
        Op::Load { op, .. } => {
            word(layout)?;
            layout.push(Slot::Number(match op {
                0x28 | 0x2c..=0x2f => Int32,
                0x29 | 0x30..=0x35 => Int64,
                0x2a => Float,
                0x2b => Double,
                _ => return None,
            }));
        }
        Op::Store { op, .. } => {
            let expected = match op {
                0x36 | 0x3a | 0x3b => Int32,
                0x37 | 0x3c..=0x3e => Int64,
                0x38 => Float,
                0x39 => Double,
                _ => return None,
            };
            if layout.pop()? != Slot::Number(expected) {
                return None;
            }
            word(layout)?;
        }
        Op::MemoryGrow => {
            word(layout)?;
            layout.push(Slot::Number(Int32));
        }
        Op::MemorySize { wide } => layout.push(Slot::Number(if wide { Int64 } else { Int32 })),
        // Spill before switching backings or checking a 64-bit operand. The
        // dispatcher performs the switch/check once at the original PC.
        Op::SelectMemory(_) => {}
        Op::Narrow { depth, .. } => {
            let index = layout.len().checked_sub(usize::from(depth) + 1)?;
            if layout[index] != Slot::Number(Int64) {
                return None;
            }
            layout[index] = Slot::Number(Int32);
        }
        Op::Widen => {
            word(layout)?;
            layout.push(Slot::Number(Int64));
        }
        Op::MemoryCopy | Op::MemoryCopyBetween { .. } | Op::MemoryFill | Op::MemoryInit(_) => {
            for _ in 0..3 {
                word(layout)?;
            }
        }
        Op::DataDrop(_) => {}
        _ => return None,
    }
    Some(())
}

// The signature graph is the same immutable graph checked by linking.
// The dynamic callee stays in the runtime (including mutable tables).
pub(super) fn call(ctx: &Context<'_>, op: Op, layout: &mut Vec<Slot>) -> Option<(bool, Roots)> {
    let (ty, tail, count) = match op {
        Op::Call {
            function,
            tail,
            params,
        } => (*ctx.functions.get(function as usize)?, tail, params),
        Op::CallIndirect {
            ty,
            tail,
            params,
            table,
        } => {
            let selector = if table.is_some() {
                Slot::Number(Type::Int32)
            } else {
                Slot::Reference
            };
            if layout.pop()? != selector {
                return None;
            }
            (ty, tail, params)
        }
        _ => return None,
    };
    let sig = ctx.types.of(ty)?;
    let split = layout.len().checked_sub(count as usize)?;
    // A vector is two words in both lists.
    if !sig
        .coarse(false)
        .into_iter()
        .map(slot)
        .eq(layout[split..].iter().copied())
    {
        return None;
    }
    layout.truncate(split);
    let roots = Roots::new(layout)?;
    layout.extend(sig.coarse(true).into_iter().map(slot));
    (layout.len() <= SLOTS).then_some((tail, roots))
}

/// Types the continuation of an instruction that the dispatcher performs as
/// one step. `pc` is its index in `f`. The roots are returned for those that
/// can suspend the frame.
pub(super) fn step(f: &Func, pc: usize, op: Op, layout: &mut Vec<Slot>) -> Option<Option<Roots>> {
    use Type::*;
    const WORD: Slot = Slot::Number(Int32);
    const WIDE: Slot = Slot::Number(Int64);
    const VECTOR: [Slot; 2] = [WIDE, WIDE];
    let mut apply = |pops: usize, pushes: &[Slot]| -> Option<()> {
        layout.truncate(layout.len().checked_sub(pops)?);
        layout.extend_from_slice(pushes);
        Some(())
    };
    match op {
        Op::Numeric(_) | Op::TruncSat(_) => numeric(op, layout)?,
        Op::Load { .. }
        | Op::Store { .. }
        | Op::MemorySize { .. }
        | Op::SelectMemory(_)
        | Op::Narrow { .. }
        | Op::Widen
        | Op::MemoryCopyBetween { .. }
        | Op::MemoryGrow
        | Op::MemoryInit(_)
        | Op::MemoryCopy
        | Op::MemoryFill
        | Op::DataDrop(_) => memory(op, layout)?,
        // A wide instruction's operands and results are pairs of words.
        Op::Wide(19 | 20) => apply(4, &VECTOR)?,
        Op::Wide(_) => apply(2, &VECTOR)?,
        Op::VectorSelect => apply(5, &VECTOR)?,
        Op::Simd(sub) => match simd::shape(u32::from(sub))? {
            Shape::Splat(_) => apply(1, &VECTOR)?,
            Shape::Unary => apply(2, &VECTOR)?,
            Shape::Binary => apply(4, &VECTOR)?,
            Shape::Ternary | Shape::Shuffle => apply(6, &VECTOR)?,
            Shape::Shift => apply(3, &VECTOR)?,
            Shape::Test => apply(2, &[WORD])?,
            _ => return None,
        },
        Op::SimdLane { op, .. } => match simd::shape(u32::from(op))? {
            Shape::Replace { .. } => apply(3, &VECTOR)?,
            Shape::Extract { .. } => {
                let result = match op {
                    0x1d => WIDE,
                    0x1f => Slot::Number(Float),
                    0x21 => Slot::Number(Double),
                    _ => WORD,
                };
                apply(2, &[result])?;
            }
            _ => return None,
        },
        Op::SimdLoad { .. } => apply(1, &VECTOR)?,
        Op::SimdStore { .. } => apply(3, &[])?,
        Op::SimdAccessLane { store: true, .. } => apply(3, &[])?,
        Op::SimdAccessLane { store: false, .. } => apply(3, &VECTOR)?,
        Op::VectorGlobalGet(_) => apply(0, &VECTOR)?,
        Op::VectorGlobalSet(_) => apply(2, &[])?,
        Op::Atomic { atomic, .. } => {
            let value = if atomic.wide { WIDE } else { WORD };
            match atomic.kind {
                AtomicKind::Load => apply(1, &[value])?,
                AtomicKind::Store => apply(2, &[])?,
                AtomicKind::Rmw(_) => apply(2, &[value])?,
                AtomicKind::Notify => apply(2, &[WORD])?,
                AtomicKind::CompareExchange => apply(3, &[value])?,
                AtomicKind::Wait => apply(3, &[WORD])?,
                AtomicKind::Fence => {}
            }
        }
        Op::TypeCheck { cast, .. } => apply(1, &[if cast { Slot::Reference } else { WORD }])?,
        Op::RefEq => apply(2, &[WORD])?,
        Op::RefNonNull | Op::RefI31 => apply(1, &[Slot::Reference])?,
        Op::I31Get { .. } => apply(1, &[WORD])?,
        Op::Gc(inner) => {
            let at = f
                .gc_effects
                .binary_search_by_key(&pc, |effect| effect.pc)
                .ok()?;
            let effect = f.gc_effects.get(at)?;
            let read = |access: Access| match access {
                Access::I8 | Access::I16 => Some(vec![WORD]),
                Access::Word => Some(vec![slot(effect.word?)]),
                Access::Ref | Access::Func => Some(vec![Slot::Reference]),
                Access::Vector => Some(VECTOR.to_vec()),
            };
            let pushes = match inner {
                gc::Op::StructNew { .. }
                | gc::Op::ArrayNew { .. }
                | gc::Op::ArrayNewFixed { .. }
                | gc::Op::ArrayNewData { .. }
                | gc::Op::ArrayNewElem { .. } => vec![Slot::Reference],
                gc::Op::StructGet { access, .. } | gc::Op::ArrayGet { access, .. } => read(access)?,
                gc::Op::ArrayLen => vec![WORD],
                gc::Op::StructSet { .. }
                | gc::Op::ArraySet { .. }
                | gc::Op::ArrayFill { .. }
                | gc::Op::ArrayCopy { .. }
                | gc::Op::ArrayInitData { .. }
                | gc::Op::ArrayInitElem { .. } => vec![],
            };
            apply(effect.pops as usize, &pushes)?;
        }
        _ => return resource(op, layout),
    }
    Some(None)
}

// Operations without an equivalent B3 node use explicit runtime exits.
// Keep their exact signedness, NaN, saturation and conversion traps.
pub(super) fn numeric(op: Op, layout: &mut Vec<Slot>) -> Option<()> {
    use Type::*;
    let (a, b, result) = match op {
        Op::Numeric(0x90) => (Float, None, Float),
        Op::Numeric(0x9e) => (Double, None, Double),
        Op::Numeric(0x98) => (Float, Some(Float), Float),
        Op::Numeric(0xa6) => (Double, Some(Double), Double),
        Op::Numeric(0xa8 | 0xa9) | Op::TruncSat(0 | 1) => (Float, None, Int32),
        Op::Numeric(0xaa | 0xab) | Op::TruncSat(2 | 3) => (Double, None, Int32),
        Op::Numeric(0xae | 0xaf) | Op::TruncSat(4 | 5) => (Float, None, Int64),
        Op::Numeric(0xb0 | 0xb1) | Op::TruncSat(6 | 7) => (Double, None, Int64),
        Op::Numeric(0xb3) => (Int32, None, Float),
        Op::Numeric(0xb5) => (Int64, None, Float),
        Op::Numeric(0xb8) => (Int32, None, Double),
        Op::Numeric(0xba) => (Int64, None, Double),
        _ => return None,
    };
    if let Some(second) = b
        && layout.pop()? != Slot::Number(second)
    {
        return None;
    }
    if layout.pop()? != Slot::Number(a) {
        return None;
    }
    layout.push(Slot::Number(result));
    Some(())
}

// Table cells, imported globals and the functions they contain can change
// on any host turn. Retain the index and slot contract, never the binding.
pub(super) fn resource(op: Op, layout: &mut Vec<Slot>) -> Option<Option<Roots>> {
    let word = Slot::Number(Type::Int32);
    let reference = Slot::Reference;
    let (args, result, suspends): (&[Slot], _, _) = match op {
        Op::GlobalGet(_, ty) => (&[], Some(slot(ty)), false),
        Op::GlobalSet(_, ty) => (&[slot(ty)], None, false),
        Op::ImportedFunctionGlobal { write: false, .. } => (&[], Some(reference), true),
        Op::ImportedFunctionGlobal { write: true, .. } => (&[reference], None, true),
        Op::TableGet(_) => (&[word], Some(reference), true),
        Op::TableSet(_) => (&[word, reference], None, true),
        Op::TableSize { wide, .. } => (
            &[],
            Some(if wide {
                Slot::Number(Type::Int64)
            } else {
                word
            }),
            false,
        ),
        Op::TableGrow(_) => (&[reference, word], Some(word), true),
        Op::TableFill(_) => (&[word, reference, word], None, true),
        Op::TableInit { .. } | Op::TableCopy { .. } => (&[word, word, word], None, true),
        Op::ElemDrop(_) => (&[], None, false),
        _ => return None,
    };
    let len = layout.len().checked_sub(args.len())?;
    if &layout[len..] != args {
        return None;
    }
    layout.truncate(len);
    let roots = if suspends {
        Some(Roots::new(layout)?)
    } else {
        None
    };
    layout.extend(result);
    Some(roots)
}
