// SPDX-License-Identifier: BSD-3-Clause
//! Typing of the `0xfe` instructions. The order of the checks and the wording
//! of the failures follow `FunctionParser::atomicLoad` and its neighbours in
//! `WasmFunctionParser.h` of WebKit revision
//! 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.

use crate::wasm::atomics::{Atomic, Kind};

use super::{Res, Ty, Validator};

impl Validator<'_, '_, '_> {
    /// Decodes one `0xfe` instruction. Unreachable code gets its immediates
    /// checked and leaves the operand stack alone.
    pub(super) fn atomic(&mut self, reachable: bool) -> Res<()> {
        let op = self.var_u32("can't parse atomic extended opcode")?;
        let Some(Atomic { kind, log2, wide }) = Atomic::decode(op) else {
            return Err(self.malformed(format!("invalid extended atomic op {op}")));
        };
        if kind == Kind::Fence {
            let Some(flags) = self.reader.parse_uint8() else {
                return Err(self.malformed("can't get flags"));
            };
            if flags != 0 {
                return Err(self.malformed(format!("flags should be 0x0 but got {flags}")));
            }
            return Ok(());
        }
        if self.module.memories.is_empty() {
            return Err(self.invalid("atomic instruction without memory"));
        }
        let what = if kind == Kind::Store { "store" } else { "load" };
        let mut alignment = self.var_u32(&format!("can't get {what} alignment"))?;
        if alignment >= 1 << 7 {
            return Err(
                self.malformed(format!("byte alignment immediate {alignment} is too large"))
            );
        }
        let mut memory = 0;
        if alignment & (1 << 6) != 0 {
            alignment &= 0b11_1111;
            memory = self.memory_index()?;
        }
        if alignment != u32::from(log2) {
            return Err(self.malformed(format!(
                "byte alignment {} does not match against atomic op's natural alignment {}",
                1u64 << alignment,
                1u64 << log2
            )));
        }
        self.memory_offset(memory)?;
        if !reachable {
            return Ok(());
        }
        let value = if wide { Ty::I64 } else { Ty::I32 };
        // The operand names and types, the last popped first.
        let operands: &[(&str, Ty, &str)] = match kind {
            Kind::Load => &[],
            Kind::Store => &[("store value", value, "value")],
            Kind::Rmw(_) => &[("value", value, "value")],
            Kind::CompareExchange => &[("value", value, "value"), ("expected", value, "expected")],
            Kind::Wait => &[("timeout", Ty::I64, "timeout"), ("value", value, "value")],
            Kind::Notify => &[("count", Ty::I32, "count")],
            Kind::Fence => &[],
        };
        let mut popped = Vec::with_capacity(operands.len());
        for &(name, expected, part) in operands {
            popped.push((self.pop(name)?, expected, part));
        }
        let pointer = match kind {
            Kind::Load => self.pop("load pointer")?,
            Kind::Store => self.pop("store pointer")?,
            _ => self.pop("pointer")?,
        };
        // Stores name the prefix byte where the others name the opcode.
        let name = if kind == Kind::Store { 0xfe } else { op };
        if pointer != self.memory_address(memory) {
            return Err(self.invalid(format!("{name} pointer type mismatch")));
        }
        // The engine checks `expected` before `value`, and the value of a wait
        // before its timeout.
        for &(actual, expected, part) in popped.iter().rev() {
            if actual != expected {
                return Err(self.invalid(format!("{name} {part} type mismatch")));
            }
        }
        match kind {
            Kind::Store => {}
            Kind::Wait | Kind::Notify => self.push(Ty::I32),
            _ => self.push(value),
        }
        Ok(())
    }
}
