// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (TryNode::emitBytecode)
// and BytecodeGenerator.cpp (emitJumpViaFinallyIfNeeded,
// emitReturnViaFinallyIfNeeded and emitFinallyCompletion).
// See WEBKIT-LICENSES and ../interpreter/COPYING.LIB.

use super::*;

// The active control index distinguishes a jump within the protected
// statement from a jump that must leave it. Returns leave every region.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Transfer {
    Jump { index: usize, target: Label },
    Return(i32),
}

pub(super) struct Region {
    start: usize,
    temp: usize,
}

pub(super) struct Finally {
    entry: Label,
    control_depth: usize,
    continue_target: Option<Label>,
    kind: i32,
    value: i32,
    transfers: Vec<Transfer>,
}

// Tags live in ordinary frame registers, separately for each nested try.
const NORMAL: i32 = 0;
const THROW: i32 = 1;
const FIRST_TRANSFER: i32 = 2;

impl Compiler<'_> {
    pub(super) fn transfer(&mut self, transfer: Transfer) -> Result<()> {
        let Some(cleanup) = self.finalizers.last_mut().filter(|f| match transfer {
            Transfer::Jump { index, target } => {
                index < f.control_depth && Some(target) != f.continue_target
            }
            Transfer::Return(_) => true,
        }) else {
            return match transfer {
                Transfer::Return(reg) => self.emit("op_ret", &[Register(reg)]),
                Transfer::Jump { target, .. } => {
                    self.out.branch(opcode("op_jmp"), &[], target)?;
                    Ok(())
                }
            };
        };

        // All return sites share one saved value and one continuation.
        let resume = match transfer {
            Transfer::Return(_) => Transfer::Return(cleanup.value),
            jump => jump,
        };
        let tag = match cleanup.transfers.iter().position(|&t| t == resume) {
            Some(i) => i,
            None => {
                cleanup.transfers.push(resume);
                cleanup.transfers.len() - 1
            }
        };
        let (entry, kind, value) = (cleanup.entry, cleanup.kind, cleanup.value);
        if let Transfer::Return(reg) = transfer {
            self.mov(value, reg)?;
        }
        let tag = self.transfer_tag(tag)?;
        self.mov(kind, tag)?;
        self.out.branch(opcode("op_jmp"), &[], entry)?;
        Ok(())
    }

    fn transfer_tag(&mut self, index: usize) -> Result<i32> {
        let tag = i32::try_from(index)
            .ok()
            .and_then(|n| n.checked_add(FIRST_TRANSFER))
            .ok_or(Error::Limit)?;
        self.constant(Word::from_i32(tag))
    }

    pub(super) fn reset_completion(&mut self) -> Result<()> {
        if self.is_script() {
            let undefined = self.constant(Word::UNDEFINED)?;
            self.mov(self.completion, undefined)?;
        }
        Ok(())
    }

    pub(super) fn try_statement(
        &mut self,
        p: &Program,
        body: StmtId,
        handler: Option<&(Option<Box<parser::BindingElement>>, StmtId)>,
        finalizer: Option<StmtId>,
        depth: u16,
    ) -> Result<()> {
        self.reset_completion()?;
        let Some(block) = finalizer else {
            return self.try_catch(p, body, handler, depth);
        };

        let guard = self.protect_region(None)?;
        self.try_catch(p, body, handler, depth)?;
        let cleanup = self.begin_cleanup(guard)?;

        // A normally completing finally ignores its own statement value.
        // A break or continue from finally instead carries that new value.
        let saved = if self.is_script() {
            let saved = self.snapshot(self.completion)?;
            self.reset_completion()?;
            Some(saved)
        } else {
            None
        };
        self.block(p, block, depth)?;
        if let Some(saved) = saved {
            self.mov(self.completion, saved)?;
        }

        self.resume_completion(cleanup)
    }

    // Pop before emitting cleanup so abrupt completion only targets
    // enclosing handlers. Inner catch clauses were registered first.
    fn begin_cleanup(&mut self, guard: Region) -> Result<Finally> {
        let end = self.out.position();
        let cleanup = self.finalizers.pop().unwrap();
        let normal = self.constant(Word::from_i32(NORMAL))?;
        self.mov(cleanup.kind, normal)?;
        self.out.branch(opcode("op_jmp"), &[], cleanup.entry)?;
        self.handlers.push(interpreter::Handler {
            range: guard.start..end,
            temporaries: guard.temp..self.locals as usize,
            target: self.out.position(),
            binding: cleanup.value,
        });
        let thrown = self.constant(Word::from_i32(THROW))?;
        self.mov(cleanup.kind, thrown)?;
        self.out.bind(cleanup.entry)?;
        Ok(cleanup)
    }

    pub(super) fn finish_resource(
        &mut self,
        guard: Region,
        trailing: Option<i32>,
        dispose: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let cleanup = self.begin_cleanup(guard)?;
        self.catch_disposal(cleanup.kind, cleanup.value, dispose)?;
        if let Some(state) = trailing {
            self.flush_async_disposal(state)?;
        }
        self.resume_completion(cleanup)
    }

    // Each failed disposal replaces a pending return or jump. Only an
    // earlier throw participates in the suppression chain.
    pub(super) fn catch_disposal(
        &mut self,
        kind: i32,
        value: i32,
        dispose: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let error = self.local()?;
        let first = self.locals as usize;
        let start = self.out.position();
        dispose(self)?;
        let end = self.out.position();
        let resume = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], resume)?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            temporaries: first..self.locals as usize,
            target: self.out.position(),
            binding: error,
        });
        let replace = self.out.new_label();
        let thrown = self.constant(Word::from_i32(THROW))?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(kind), Register(thrown)],
            replace,
        )?;
        let combined = self.emit_call(
            Callee::Host(Host::SuppressError),
            &[error, value],
            (0, 0),
            false,
        )?;
        self.mov(error, combined)?;
        self.out.bind(replace)?;
        self.mov(kind, thrown)?;
        self.mov(value, error)?;
        self.out.bind(resume)?;
        Ok(())
    }

    // IteratorClose runs only on transfers that leave the consumer.
    // A local continue (or a normal step) goes straight back to next.
    pub(super) fn protect_iterator(&mut self, continue_target: Option<Label>) -> Result<Region> {
        self.protect_region(continue_target)
    }

    pub(super) fn protect_region(&mut self, continue_target: Option<Label>) -> Result<Region> {
        let cleanup = Finally {
            entry: self.out.new_label(),
            control_depth: self.controls.len(),
            continue_target,
            kind: self.local()?,
            value: self.local()?,
            transfers: Vec::new(),
        };
        self.finalizers.push(cleanup);
        Ok(Region {
            start: self.out.position(),
            temp: self.locals as usize,
        })
    }

    pub(super) fn finish_iterator(
        &mut self,
        guard: Region,
        iter: &enumeration::IteratorRegs,
        normal: Label,
    ) -> Result<()> {
        let cleanup = self.finalizers.pop().unwrap();
        let end = self.out.position();
        self.out.branch(opcode("op_jmp"), &[], normal)?;
        self.handlers.push(interpreter::Handler {
            range: guard.start..end,
            temporaries: guard.temp..self.locals as usize,
            target: self.out.position(),
            binding: cleanup.value,
        });
        let thrown = self.constant(Word::from_i32(THROW))?;
        self.mov(cleanup.kind, thrown)?;
        self.out.bind(cleanup.entry)?;
        let resume = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(iter.script)], resume)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], resume)?;
        // A pending exception takes precedence over errors getting or
        // calling return. For break/return the close error replaces it.
        let error = self.local()?;
        let start = self.out.position();
        let first = self.locals as usize;
        self.close_loop_iterator(iter)?;
        let end = self.out.position();
        self.out.branch(opcode("op_jmp"), &[], resume)?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            temporaries: first..self.locals as usize,
            target: self.out.position(),
            binding: error,
        });
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(cleanup.kind), Register(thrown)],
            resume,
        )?;
        self.emit("op_throw", &[Register(error)])?;
        self.out.bind(resume)?;
        self.resume_completion(cleanup)
    }

    fn resume_completion(&mut self, cleanup: Finally) -> Result<()> {
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(cleanup.kind)], done)?;
        for (i, transfer) in cleanup.transfers.into_iter().enumerate() {
            let next = self.out.new_label();
            let tag = self.transfer_tag(i)?;
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(cleanup.kind), Register(tag)],
                next,
            )?;
            self.transfer(transfer)?;
            self.out.bind(next)?;
        }
        self.emit("op_throw", &[Register(cleanup.value)])?;
        self.out.bind(done)?;
        Ok(())
    }

    fn try_catch(
        &mut self,
        p: &Program,
        body: StmtId,
        handler: Option<&(Option<Box<parser::BindingElement>>, StmtId)>,
        depth: u16,
    ) -> Result<()> {
        let Some((parameter, block)) = handler else {
            return self.block(p, body, depth);
        };
        let start = self.out.position();
        let first_temp = self.locals as usize;
        self.block(p, body, depth)?;
        let range = start..self.out.position();
        let temporaries = first_temp..self.locals as usize;
        let done = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], done)?;
        let binding = self.local()?;
        self.handlers.push(interpreter::Handler {
            range,
            temporaries,
            target: self.out.position(),
            binding,
        });
        self.reset_completion()?;
        self.scopes.push(Scope::new());
        if let Some(parameter) = parameter {
            if !self.controls.is_empty() {
                self.fresh_environment()?;
            }
            if let parser::BindingPattern::Identifier(name) = &parameter.pattern {
                // Unwinding writes a temporary before the catch scope
                // can preserve its previous iteration's binding.
                let reg = if self.controls.is_empty() {
                    binding
                } else {
                    self.snapshot(binding)?
                };
                self.scopes
                    .last_mut()
                    .unwrap()
                    .insert(name.clone(), Entry::local(self.level, reg, true));
            } else {
                // All names start in TDZ. Defaults see earlier bindings and
                // the enclosing scope, never lexical declarations in the body.
                let mut names = Vec::new();
                parameter.names(&mut names);
                for (name, _) in names {
                    self.reserve_local_lexical(name, true)?;
                }
                self.bind_pattern(p, DeclKind::Let, parameter, binding, depth)?;
            }
        }
        self.block(p, *block, depth)?;
        self.leave_scope();
        self.out.bind(done)?;
        Ok(())
    }
}
