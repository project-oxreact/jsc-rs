// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (ArrayNode::emitBytecode)
// and BytecodeGenerator.cpp (emitEnumeration, emitCall and emitCallVarargs).
// See WEBKIT-LICENSES and ../interpreter/COPYING.LIB.

use super::*;

pub(super) enum List {
    Array { elisions: bool },
    Arguments,
}

pub(super) fn contains<'a>(p: &Program, ids: impl IntoIterator<Item = &'a ExprId>) -> bool {
    ids.into_iter()
        .any(|&id| matches!(p.expr(id).kind, ExprKind::Spread(_)))
}

impl Compiler<'_> {
    pub(super) fn spread_arguments(
        &mut self,
        p: &Program,
        arguments: &[ExprId],
        depth: u16,
    ) -> Result<i32> {
        self.spread_list(
            p,
            arguments.iter().copied().map(Some),
            depth,
            List::Arguments,
        )
    }

    // A call uses a private array, so later argument expressions cannot
    // change already expanded values. Each spread runs to exhaustion before
    // evaluation of the next expression starts.
    pub(super) fn spread_list(
        &mut self,
        p: &Program,
        items: impl Iterator<Item = Option<ExprId>>,
        depth: u16,
        list: List,
    ) -> Result<i32> {
        let array = self.local()?;
        let zero = self.constant(Word::from_i32(0))?;
        self.emit("op_new_array_with_size", &[Register(array), Register(zero)])?;
        let index = self.snapshot(zero)?;
        // Bound materialization like Array.from and Interpreter::maxArguments.
        // Never allocate based on the (possibly sparse) input's length.
        // For calls, keep one extra item to signal overflow at the call.
        // Continue evaluating all remaining arguments before it throws.
        let limit = self.constant(Word::from_i32(match list {
            List::Array { .. } => 1 << 20,
            List::Arguments => interpreter::MAX_ARGUMENTS as i32 + 1,
        }))?;
        let overflow = matches!(list, List::Array { .. }).then(|| self.out.new_label());
        let append = |c: &mut Self, value: Option<i32>| -> Result<()> {
            let full = overflow.unwrap_or_else(|| c.out.new_label());
            c.out.branch(
                opcode("op_jstricteq"),
                &[Register(index), Register(limit)],
                full,
            )?;
            // Only a syntactic elision skips definition. A hole in an
            // iterable performs Get and produces an own element here.
            if let Some(value) = value {
                c.set_member((array, index), value, true)?;
            }
            c.emit("op_inc", &[Register(index), Unsigned(0)])?;
            if overflow.is_none() {
                c.out.bind(full)?;
            }
            Ok(())
        };

        let mut needs_length = false;
        for item in items {
            let Some(id) = item else {
                needs_length = true;
                append(self, None)?;
                continue;
            };
            let ExprKind::Spread(operand) = p.expr(id).kind else {
                needs_length = false;
                let value = self.expr(p, id, depth)?;
                append(self, Some(value))?;
                continue;
            };

            let source = self.expr(p, operand, depth)?;
            // JSC uses the spread helper's diagnostics for dense lists and
            // ordinary iterator diagnostics when the literal has elisions.
            if !matches!(list, List::Array { elisions: true }) {
                self.spread_sites.push(self.out.position());
            }
            let iter = self.open_iterator(source, true)?;
            let step = self.out.new_label();
            let stop = self.out.new_label();
            self.out.bind(step)?;
            self.iterator_next(&iter)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(iter.done)], stop)?;
            append(self, Some(iter.item))?;
            self.out.branch(opcode("op_jmp"), &[], step)?;
            self.out.bind(stop)?;
            let undefined = self.constant(Word::UNDEFINED)?;
            self.mov(iter.state, undefined)?;
        }

        // An elision followed only by empty spreads also extends length.
        if needs_length {
            let key = self.constant(RuntimeValue::text("length"))?;
            self.set_member((array, key), index, false)?;
        }
        if let Some(overflow) = overflow {
            let done = self.out.new_label();
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(overflow)?;
            // This cap bounds the interpreter's dense allocation. It is not
            // an ECMAScript limit that user code can catch and recover from.
            self.emit_call(Callee::Host(Host::ArraySpreadLimit), &[], (0, 0), false)?;
            self.out.bind(done)?;
        }
        Ok(array)
    }
}
