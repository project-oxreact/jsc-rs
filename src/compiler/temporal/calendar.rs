// SPDX-License-Identifier: BSD-3-Clause
//! Calendar-dependent observable reads shared by the date frames.
use super::*;

pub(super) struct DateFields {
    pub(super) values: [i32; 4],
    pub(super) era: [i32; 2],
    pub(super) any: i32,
}

impl Compiler<'_> {
    pub(super) fn calendar_for_bag(&mut self, item: i32) -> Result<i32> {
        let calendar = self.temporal_host(TemporalOp::CalendarSlot, &[item])?;
        let absent = self.emit_call(Callee::Host(Host::IsUndefined), &[calendar], (0, 0), false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(absent)], done)?;
        let raw = self.iterator_member(item, "calendar")?;
        let id = self.temporal_host(TemporalOp::ValidateCalendarIdentifier, &[raw])?;
        self.mov(calendar, id)?;
        self.out.bind(done)?;
        Ok(calendar)
    }

    /// ISO property bags must never observe era or eraYear getters.
    pub(super) fn read_date_era(&mut self, obj: i32, calendar: i32, any: i32) -> Result<[i32; 2]> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let present = self.constant(Word::from_bool(true))?;
        let era = self.local()?;
        let year = self.local()?;
        self.mov(era, undefined)?;
        self.mov(year, undefined)?;
        let enabled = self.temporal_host(TemporalOp::HasEra, &[calendar])?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(enabled)], done)?;
        let text = self.intl_option_text(obj, "era")?;
        self.mov(era, text)?;
        let missing = self.emit_call(Callee::Host(Host::IsUndefined), &[era], (0, 0), false)?;
        let next = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(missing)], next)?;
        self.mov(any, present)?;
        self.out.bind(next)?;
        let raw = self.iterator_member(obj, "eraYear")?;
        let missing = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(missing)], done)?;
        let n = self.numeric_input(raw)?;
        let value = self.temporal_host(
            TemporalOp::ToIntegerWithTruncation("eraYear must be finite"),
            &[n],
        )?;
        self.mov(year, value)?;
        self.mov(any, present)?;
        self.out.bind(done)?;
        Ok([era, year])
    }
}
