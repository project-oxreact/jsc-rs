// SPDX-License-Identifier: BSD-3-Clause

use super::*;
use crate::interpreter::ResumeMode;

impl Compiler<'_> {
    // The yield point encodes a second local for the resume mode. Zero
    // denotes the implicit suspension after parameter initialization.
    pub(super) fn yield_expression(&mut self, src: i32) -> Result<i32> {
        let dst = self.snapshot(src)?;
        let mode = self.local()?;
        self.emit("op_yield", &[Unsigned(mode.unsigned_abs()), Register(dst)])?;
        let normal = self.out.new_label();
        let exit = self.out.new_label();
        self.resume_branch(mode, ResumeMode::Next, normal)?;
        self.resume_branch(mode, ResumeMode::Return, exit)?;
        // Execute the throw in the protected range of the original yield.
        self.emit("op_throw", &[Register(dst)])?;
        self.out.bind(exit)?;
        self.transfer(finally::Transfer::Return(dst))?;
        self.out.bind(normal)?;
        Ok(dst)
    }

    fn resume_branch(&mut self, mode: i32, test: ResumeMode, target: Label) -> Result<()> {
        let value = self.constant(Word::from_i32(test as i32))?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(mode), Register(value)],
            target,
        )?;
        Ok(())
    }
}
