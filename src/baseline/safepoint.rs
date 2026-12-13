// SPDX-License-Identifier: BSD-3-Clause
//! Precise maps for **materialized** JS values at Baseline boundaries.
//!
//! A native entry is a no-GC region. The current backend uses synthetic
//! indices into a rooted Rust table and restores its ABI saves before the
//! VM can run. Only typed values supplied by the exit bridge belong here.
//! Neither machine addresses nor bit patterns resembling cells are roots.
//! Saved indices identify JS value spills, never raw ABI register numbers.

use crate::interpreter::RuntimeValue;
mod plan;
pub use plan::{FramePlan, PlanError};

/// Bounds include the call frame header in the argument bank.
pub const MAX_FRAME_SLOTS: usize = 4096;
pub const MAX_SAVED: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Local(usize),
    Argument(usize),
    Saved(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError {
    Limit,
    InvalidSlot(Slot),
    WrongShape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    locals: usize,
    arguments: usize,
    saved: usize,
}

impl Layout {
    pub fn new(locals: usize, arguments: usize, saved: usize) -> Result<Self, MapError> {
        if saved > MAX_SAVED
            || locals.saturating_add(arguments).saturating_add(saved) > MAX_FRAME_SLOTS
        {
            return Err(MapError::Limit);
        }
        Ok(Self {
            locals,
            arguments,
            saved,
        })
    }

    fn len(self) -> usize {
        self.locals + self.arguments + self.saved
    }

    fn index(self, slot: Slot) -> Result<usize, MapError> {
        match slot {
            Slot::Local(i) if i < self.locals => Ok(i),
            Slot::Argument(i) if i < self.arguments => Ok(self.locals + i),
            Slot::Saved(i) if i < self.saved => Ok(self.locals + self.arguments + i),
            _ => Err(MapError::InvalidSlot(slot)),
        }
    }

    fn check(self, locals: usize, arguments: usize, saved: usize) -> Result<(), MapError> {
        if (locals, arguments, saved) != (self.locals, self.arguments, self.saved) {
            return Err(MapError::WrongShape);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootMap {
    layout: Layout,
    bits: Box<[u64]>,
}

impl RootMap {
    pub fn new(layout: Layout, slots: &[Slot]) -> Result<Self, MapError> {
        if slots.len() > MAX_FRAME_SLOTS {
            return Err(MapError::Limit);
        }
        let mut map = Self {
            layout,
            bits: vec![0; layout.len().div_ceil(64)].into_boxed_slice(),
        };
        for &slot in slots {
            map.insert(slot)?;
        }
        Ok(map)
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn fits(&self, locals: usize, arguments: usize) -> bool {
        self.layout.locals == locals && self.layout.arguments <= arguments && self.layout.saved == 0
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) const fn argument_slots(&self) -> usize {
        self.layout.arguments
    }

    fn insert(&mut self, slot: Slot) -> Result<(), MapError> {
        let index = self.layout.index(slot)?;
        self.bits[index / 64] |= 1 << (index % 64);
        Ok(())
    }

    #[must_use]
    pub fn contains(&self, slot: Slot) -> bool {
        self.layout
            .index(slot)
            .is_ok_and(|i| self.bits[i / 64] & (1 << (i % 64)) != 0)
    }

    /// Validate all banks before visiting anything. Constants, pending
    /// exceptions and lexical captures are rooted independently by the VM.
    pub fn visit(
        &self,
        locals: &[RuntimeValue],
        arguments: &[RuntimeValue],
        saved: &[RuntimeValue],
        mut visit: impl FnMut(Slot, &RuntimeValue),
    ) -> Result<(), MapError> {
        self.layout
            .check(locals.len(), arguments.len(), saved.len())?;
        for (bank, slot) in [
            (locals, Slot::Local as fn(usize) -> Slot),
            (arguments, Slot::Argument),
            (saved, Slot::Saved),
        ] {
            for (i, value) in bank.iter().enumerate() {
                if self.contains(slot(i)) {
                    visit(slot(i), value);
                }
            }
        }
        Ok(())
    }

    /// Preserve only live values across a collecting slow operation.
    /// Object and Symbol clones share their VM root guard. Strings and
    /// BigInts share immutable storage. Scalars must also survive recovery.
    pub fn save(
        &self,
        locals: &[RuntimeValue],
        arguments: &[RuntimeValue],
        saved: &[RuntimeValue],
    ) -> Result<SavedFrame, MapError> {
        let mut values = Vec::new();
        self.visit(locals, arguments, saved, |slot, value| {
            values.push((slot, value.clone()))
        })?;
        Ok(SavedFrame {
            layout: self.layout,
            values,
        })
    }
}

/// An owned checkpoint. Consuming recovery initializes dead slots to
/// undefined, so stale roots from the destination cannot survive an exit.
#[derive(Debug)]
pub struct SavedFrame {
    layout: Layout,
    values: Vec<(Slot, RuntimeValue)>,
}

impl SavedFrame {
    pub fn restore(
        self,
        locals: &mut [RuntimeValue],
        arguments: &mut [RuntimeValue],
        saved: &mut [RuntimeValue],
    ) -> Result<(), MapError> {
        self.layout
            .check(locals.len(), arguments.len(), saved.len())?;
        for bank in [&mut *locals, &mut *arguments, &mut *saved] {
            bank.fill(RuntimeValue::Scalar(crate::values::ValueBits::UNDEFINED));
        }
        for (slot, value) in self.values {
            match slot {
                Slot::Local(i) => locals[i] = value,
                Slot::Argument(i) => arguments[i] = value,
                Slot::Saved(i) => saved[i] = value,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_mismatches_are_checked_before_visiting_or_writing() {
        assert_eq!(Layout::new(usize::MAX, 1, 1), Err(MapError::Limit));
        assert_eq!(Layout::new(0, 0, MAX_SAVED + 1), Err(MapError::Limit));
        let layout = Layout::new(1, 1, 0).unwrap();
        assert_eq!(
            RootMap::new(layout, &[Slot::Saved(0)]),
            Err(MapError::InvalidSlot(Slot::Saved(0)))
        );
        let map = RootMap::new(layout, &[Slot::Local(0)]).unwrap();
        let mut locals = [RuntimeValue::text("intact")];
        assert_eq!(
            map.visit(&locals, &[], &[], |_, _| panic!()),
            Err(MapError::WrongShape)
        );
        let snapshot = map.save(&locals, &locals, &[]).unwrap();
        assert_eq!(
            snapshot.restore(&mut locals, &mut [], &mut []),
            Err(MapError::WrongShape)
        );
        assert_eq!(locals[0], RuntimeValue::text("intact"));
    }

    #[test]
    fn checkpoint_preserves_object_and_symbol_identity_across_word_boundaries() {
        let source = "const keep={}; print(keep,Symbol(),keep)";
        let script = crate::compiler::compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut seen = false;
        script
            .execute_value_with_output(20_000, |args| {
                let map = RootMap::new(
                    Layout::new(65, 1, 1).unwrap(),
                    &[
                        Slot::Local(64),
                        Slot::Argument(0),
                        Slot::Saved(0),
                        Slot::Saved(0),
                    ],
                )
                .unwrap();
                let mut locals = vec![args[0].clone(); 65];
                let mut argv = [args[1].clone()];
                let mut saved = [args[2].clone()];
                let checkpoint = map.save(&locals, &argv, &saved).unwrap();
                assert_eq!(checkpoint.values.len(), 3);
                checkpoint
                    .restore(&mut locals, &mut argv, &mut saved)
                    .unwrap();
                assert!(
                    locals[..64]
                        .iter()
                        .all(|v| v.as_scalar().unwrap().is_undefined())
                );
                assert_eq!(locals[64], saved[0]);
                assert_eq!(argv[0], args[1]);
                seen = true;
            })
            .unwrap();
        assert!(seen);
    }
}
