// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (SwitchNode::emitBytecode
// and CaseBlockNode::emitBytecodeForBlock). See WEBKIT-LICENSES and
// ../interpreter/COPYING.LIB.

use super::*;

impl Compiler<'_> {
    pub(super) fn is_switch_scope(&self, index: usize) -> bool {
        self.controls
            .iter()
            .rev()
            .any(|control| matches!(control, Control::Switch { scope, .. } if *scope == index))
    }

    pub(super) fn switch(
        &mut self,
        p: &Program,
        discriminant: ExprId,
        cases: &[parser::SwitchCase],
        depth: u16,
    ) -> Result<()> {
        if self.is_script() {
            let undefined = self.constant(Word::UNDEFINED)?;
            self.mov(self.completion, undefined)?;
        }
        // Only the discriminant runs in the enclosing scope. Even the first
        // case test can see the uninitialized bindings of the last clause.
        let value = self.expr(p, discriminant, depth)?;
        let stop = self.out.new_label();
        self.controls.push(Control::Switch {
            stop,
            scope: self.scopes.len(),
        });
        let body: Vec<_> = cases
            .iter()
            .flat_map(|case| case.body.iter().copied())
            .collect();
        self.enter_block(p, &body, depth)?;

        // Use JSC's comparison chain for all cases. A default in the middle
        // is selected only after all tests miss, including those after it.
        let mut fallback = stop;
        let mut labels = Vec::with_capacity(cases.len());
        for case in cases {
            let label = self.out.new_label();
            labels.push(label);
            if let Some(test) = case.test {
                let candidate = self.expr(p, test, depth)?;
                self.out.branch(
                    opcode("op_jstricteq"),
                    &[Register(value), Register(candidate)],
                    label,
                )?;
            } else {
                fallback = label;
            }
        }
        self.out.branch(opcode("op_jmp"), &[], fallback)?;

        // Emit bodies contiguously so falling through never retests a case.
        for (case, label) in cases.iter().zip(labels) {
            self.out.bind(label)?;
            for &id in &case.body {
                self.statement(p, id, depth)?;
            }
        }
        self.leave_scope();
        self.controls.pop();
        self.out.bind(stop)?;
        Ok(())
    }
}
