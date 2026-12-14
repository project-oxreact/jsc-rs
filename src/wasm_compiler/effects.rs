// SPDX-License-Identifier: BSD-3-Clause
//! Type the continuations of checked runtime effects. Memory is always
//! accessed through State after spilling, never through a hoisted pointer.

use super::*;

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
        Op::MemorySize => layout.push(Slot::Number(Int32)),
        Op::MemoryCopy | Op::MemoryFill | Op::MemoryInit(_) => {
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
    let sig = ctx.types.get(ty)?;
    let split = layout.len().checked_sub(count as usize)?;
    for (i, &actual) in layout[split..].iter().enumerate() {
        if actual != slot(sig.slot(false, i)?.coarse()?) {
            return None;
        }
    }
    if sig.slot(false, count as usize).is_some() {
        return None;
    }
    layout.truncate(split);
    let roots = Roots::new(layout)?;
    for i in 0..=GPR_COUNT as usize {
        let Some(result) = sig.slot(true, i) else {
            return Some((tail, roots));
        };
        layout.push(slot(result.coarse()?));
    }
    None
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
        Op::TableSize(_) => (&[], Some(word), false),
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
