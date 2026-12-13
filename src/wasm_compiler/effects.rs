// SPDX-License-Identifier: BSD-3-Clause
//! Type the continuations of checked runtime effects. Memory is always
//! accessed through State after spilling, never through a hoisted pointer.

use super::*;

pub(super) fn memory(op: Op, layout: &mut Vec<Type>) -> Option<()> {
    use Type::*;
    let word = |stack: &mut Vec<Type>| (stack.pop()? == Int32).then_some(());
    match op {
        Op::Load { op, .. } => {
            word(layout)?;
            layout.push(match op {
                0x28 | 0x2c..=0x2f => Int32,
                0x29 | 0x30..=0x35 => Int64,
                0x2a => Float,
                0x2b => Double,
                _ => return None,
            });
        }
        Op::Store { op, .. } => {
            let expected = match op {
                0x36 | 0x3a | 0x3b => Int32,
                0x37 | 0x3c..=0x3e => Int64,
                0x38 => Float,
                0x39 => Double,
                _ => return None,
            };
            if layout.pop()? != expected {
                return None;
            }
            word(layout)?;
        }
        Op::MemoryGrow => {
            word(layout)?;
            layout.push(Int32);
        }
        Op::MemorySize => layout.push(Int32),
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
